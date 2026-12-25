use super::*;

pub(super) fn validated_composition_paths(
    attempt: &CompositionAttempt,
    owner_pid: u32,
) -> Option<(PathBuf, PathBuf)> {
    let worktree = PathBuf::from(&attempt.isolated_worktree);
    if !worktree.is_absolute()
        || worktree.file_name().and_then(|name| name.to_str()) != Some("composition")
    {
        return None;
    }
    let parent = worktree.parent()?.to_path_buf();
    let parent_name = parent.file_name()?.to_str()?;
    let suffix = parent_name.strip_prefix("ai-cockpit-composition-")?;
    let (pid, suffix) = suffix.split_once('-')?;
    let mut components = suffix.split('-');
    let timestamp = components.next()?.parse::<u128>().ok()?;
    let sequence_is_valid = match components.next() {
        Some(sequence) => sequence.parse::<u64>().is_ok(),
        None => true,
    };
    if pid.parse::<u32>().ok()? != owner_pid
        || timestamp == 0
        || !sequence_is_valid
        || components.next().is_some()
    {
        return None;
    }
    let canonical_temp = fs::canonicalize(std::env::temp_dir()).ok()?;
    let canonical_parent_parent = fs::canonicalize(parent.parent()?).ok()?;
    if canonical_parent_parent != canonical_temp {
        return None;
    }
    if let Ok(metadata) = fs::symlink_metadata(&parent)
        && (!metadata.is_dir() || metadata.file_type().is_symlink())
    {
        return None;
    }
    if let Ok(metadata) = fs::symlink_metadata(&worktree)
        && (!metadata.is_dir() || metadata.file_type().is_symlink())
    {
        return None;
    }
    Some((worktree, parent))
}

pub(super) fn worktree_is_registered(
    repository_root: &Path,
    worktree: &Path,
) -> Result<bool, CompositionError> {
    let listed = git_command(repository_root, &["worktree", "list", "--porcelain"]);
    if !listed.success {
        return Err(CompositionError::Serialization(format!(
            "cannot verify interrupted worktree registration: {}",
            bounded(&listed.stderr)
        )));
    }
    let expected = fs::canonicalize(worktree).unwrap_or_else(|_| worktree.to_path_buf());
    Ok(listed.stdout.lines().any(|line| {
        line.strip_prefix("worktree ").is_some_and(|path| {
            let listed = PathBuf::from(path);
            fs::canonicalize(&listed).unwrap_or(listed) == expected
        })
    }))
}

#[cfg(unix)]
pub(super) fn process_liveness_probe(pid: u32) -> (bool, i32, Option<i32>) {
    let result = unsafe { libc::kill(pid as libc::pid_t, 0) };
    if result == 0 {
        return (true, result, None);
    }
    let errno = std::io::Error::last_os_error().raw_os_error();
    (errno != Some(libc::ESRCH), result, errno)
}

#[cfg(windows)]
pub(super) fn process_is_alive(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_INVALID_PARAMETER, GetLastError, STILL_ACTIVE,
    };
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return GetLastError() != ERROR_INVALID_PARAMETER;
        }
        let mut exit_code = 0;
        let inspected = GetExitCodeProcess(handle, &mut exit_code) != 0;
        CloseHandle(handle);
        !inspected || exit_code == STILL_ACTIVE as u32
    }
}

#[cfg(all(unix, not(target_os = "linux")))]
pub(super) fn process_group_is_alive(process_group_id: u32) -> bool {
    let result = unsafe { libc::kill(-(process_group_id as libc::pid_t), 0) };
    if result == 0 {
        return true;
    }
    !matches!(
        std::io::Error::last_os_error().raw_os_error(),
        Some(code) if code == libc::ESRCH
    )
}

#[cfg(target_os = "linux")]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct LinuxProcessGroupMember {
    pub(super) process_id: u32,
    pub(super) state: char,
    pub(super) start_time_ticks: u64,
    pub(super) process_group_id: u32,
    pub(super) session_id: u32,
}

#[cfg(target_os = "linux")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LinuxProcessGroupLiveness {
    Active,
    Exited,
    Unknown,
}

#[cfg(target_os = "linux")]
#[derive(Debug, Error)]
pub(super) enum LinuxProcessGroupScanError {
    #[error("proc scan could not read {path} after enumeration: {source}")]
    StatEntryDisappeared {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("{0}")]
    Other(String),
}

#[cfg(target_os = "linux")]
pub(super) const MAX_LINUX_PROC_SCAN_ENTRIES: usize = 65_536;

#[cfg(target_os = "linux")]
pub(super) const MAX_LINUX_PROC_SCAN_DURATION: Duration = Duration::from_millis(500);

#[cfg(target_os = "linux")]
pub(super) const LINUX_PROC_STABILITY_DELAY: Duration = Duration::from_millis(10);

#[cfg(target_os = "linux")]
pub(super) const MAX_LINUX_COMPOSITION_DESCENDANT_REAP_DURATION: Duration = Duration::from_secs(3);

#[cfg(target_os = "linux")]
pub(super) const MAX_LINUX_PROC_GROUP_SCAN_ATTEMPTS: usize = 3;

#[cfg(target_os = "linux")]
pub(super) const MAX_LINUX_PROC_GROUP_OBSERVATION_DURATION: Duration = Duration::from_secs(3);

#[cfg(target_os = "linux")]
pub(super) fn trace_linux_group_scan(
    process_group_id: u32,
    attempt_index: usize,
    phase: &str,
    result: &Result<Vec<LinuxProcessGroupMember>, LinuxProcessGroupScanError>,
) {
    if std::env::var("AI_COCKPIT_COMPOSITION_RECONCILE_TRACE").as_deref() != Ok("1") {
        return;
    }
    match result {
        Ok(members) => {
            let bounded_members = members
                .iter()
                .take(8)
                .map(|member| {
                    format!(
                        "{}:{}:{}:{}:{}",
                        member.process_id,
                        member.state,
                        member.start_time_ticks,
                        member.process_group_id,
                        member.session_id
                    )
                })
                .collect::<Vec<_>>();
            reconciliation_trace(&format!(
                "stage=group_scan pgid={process_group_id} attempt={} phase={phase} target_member_count={} target_members={bounded_members:?}",
                attempt_index + 1,
                members.len()
            ));
        }
        Err(error) => {
            let category = match error {
                LinuxProcessGroupScanError::StatEntryDisappeared { .. } => "stat_disappeared",
                LinuxProcessGroupScanError::Other(message) => {
                    reconciliation_error_category(message)
                }
            };
            reconciliation_trace(&format!(
                "stage=group_scan pgid={process_group_id} attempt={} phase={phase} error_category={category}",
                attempt_index + 1
            ));
        }
    }
}

#[cfg(target_os = "linux")]
pub(super) fn parse_linux_process_stat(
    process_id: u32,
    stat: &str,
) -> Result<LinuxProcessGroupMember, String> {
    let command_open = stat
        .find('(')
        .ok_or_else(|| "proc stat is missing command opener".to_string())?;
    let parsed_process_id = stat[..command_open]
        .trim()
        .parse::<u32>()
        .map_err(|_| "proc stat has an invalid process id".to_string())?;
    if parsed_process_id != process_id {
        return Err("proc stat process id does not match its directory".into());
    }
    let command_close = stat
        .rfind(')')
        .filter(|close| *close > command_open)
        .ok_or_else(|| "proc stat is missing command terminator".to_string())?;
    let mut tokens = stat[command_close + 1..].split_whitespace();
    let mut fields = [""; 20];
    for field in &mut fields {
        *field = tokens
            .next()
            .ok_or_else(|| "proc stat has too few fields".to_string())?;
    }
    let state = fields[0]
        .chars()
        .next()
        .ok_or_else(|| "proc stat has an empty state".to_string())?;
    let process_group_id = fields[2]
        .parse::<u32>()
        .map_err(|_| "proc stat has an invalid process group id".to_string())?;
    let session_id = fields[3]
        .parse::<u32>()
        .map_err(|_| "proc stat has an invalid session id".to_string())?;
    let start_time_ticks = fields[19]
        .parse::<u64>()
        .map_err(|_| "proc stat has an invalid starttime".to_string())?;
    Ok(LinuxProcessGroupMember {
        process_id,
        state,
        start_time_ticks,
        process_group_id,
        session_id,
    })
}

#[cfg(target_os = "linux")]
pub(super) fn parse_linux_process_parent_id(process_id: u32, stat: &str) -> Result<u32, String> {
    let command_open = stat
        .find('(')
        .ok_or_else(|| "proc stat is missing command opener".to_string())?;
    let parsed_process_id = stat[..command_open]
        .trim()
        .parse::<u32>()
        .map_err(|_| "proc stat has an invalid process id".to_string())?;
    if parsed_process_id != process_id {
        return Err("proc stat process id does not match its directory".into());
    }
    let command_close = stat
        .rfind(')')
        .filter(|close| *close > command_open)
        .ok_or_else(|| "proc stat is missing command terminator".to_string())?;
    let fields = stat[command_close + 1..]
        .split_whitespace()
        .collect::<Vec<_>>();
    fields
        .get(1)
        .ok_or_else(|| "proc stat has too few fields to read parent PID".to_string())?
        .parse::<u32>()
        .map_err(|_| "proc stat has an invalid parent PID".to_string())
}

#[cfg(target_os = "linux")]
pub(super) fn read_linux_process_group_leader_identity(
    proc_root: &Path,
    process_group_id: u32,
) -> Result<ProcessGroupLeaderIdentity, String> {
    let stat_path = proc_root.join(process_group_id.to_string()).join("stat");
    let stat = fs::read_to_string(&stat_path).map_err(|error| {
        format!(
            "cannot read process-group leader stat {}: {error}",
            stat_path.display()
        )
    })?;
    let leader = parse_linux_process_stat(process_group_id, &stat)?;
    if leader.process_id != process_group_id
        || leader.process_group_id != process_group_id
        || leader.start_time_ticks == 0
    {
        return Err("observed process is not the expected process-group leader".into());
    }
    Ok(ProcessGroupLeaderIdentity {
        leader_pid: leader.process_id,
        leader_start_time_ticks: leader.start_time_ticks,
        process_group_id: leader.process_group_id,
        session_id: leader.session_id,
    })
}

#[cfg(target_os = "linux")]
pub(super) fn scan_linux_process_group_once(
    proc_root: &Path,
    process_group_id: u32,
    maximum_entries: usize,
    scan_deadline: Instant,
) -> Result<Vec<LinuxProcessGroupMember>, LinuxProcessGroupScanError> {
    let entries = fs::read_dir(proc_root).map_err(|error| {
        LinuxProcessGroupScanError::Other(format!(
            "cannot enumerate proc root {}: {error}",
            proc_root.display()
        ))
    })?;
    let mut numeric_entries = 0usize;
    let mut members = Vec::new();
    for entry in entries {
        if Instant::now() >= scan_deadline {
            return Err(LinuxProcessGroupScanError::Other(
                "proc scan exceeded its time budget".into(),
            ));
        }
        let entry = entry.map_err(|error| {
            LinuxProcessGroupScanError::Other(format!("proc scan directory race: {error}"))
        })?;
        let Some(process_id) = entry
            .file_name()
            .to_str()
            .and_then(|name| name.parse::<u32>().ok())
        else {
            continue;
        };
        numeric_entries = numeric_entries.saturating_add(1);
        if numeric_entries > maximum_entries {
            return Err(LinuxProcessGroupScanError::Other(
                "proc scan exceeded its entry budget".into(),
            ));
        }
        let stat_path = entry.path().join("stat");
        let stat = fs::read_to_string(&stat_path).map_err(|source| {
            if source.kind() == std::io::ErrorKind::NotFound {
                LinuxProcessGroupScanError::StatEntryDisappeared {
                    path: stat_path.clone(),
                    source,
                }
            } else {
                LinuxProcessGroupScanError::Other(format!(
                    "proc scan could not read {}: {source}",
                    stat_path.display()
                ))
            }
        })?;
        let process = parse_linux_process_stat(process_id, &stat).map_err(|error| {
            LinuxProcessGroupScanError::Other(format!(
                "proc scan could not parse {}: {error}",
                stat_path.display()
            ))
        })?;
        if process.process_group_id == process_group_id {
            members.push(process);
        }
    }
    if Instant::now() >= scan_deadline {
        return Err(LinuxProcessGroupScanError::Other(
            "proc scan exceeded its time budget".into(),
        ));
    }
    members.sort_by_key(|member| {
        (
            member.process_id,
            member.start_time_ticks,
            member.process_group_id,
        )
    });
    Ok(members)
}

#[cfg(target_os = "linux")]
pub(super) fn classify_linux_process_group_scans(
    process_group_id: u32,
    leader_identity: Option<&ProcessGroupLeaderIdentity>,
    first: &[LinuxProcessGroupMember],
    second: &[LinuxProcessGroupMember],
) -> LinuxProcessGroupLiveness {
    let identity_keys = |members: &[LinuxProcessGroupMember]| {
        members
            .iter()
            .map(|member| {
                (
                    member.process_id,
                    member.start_time_ticks,
                    member.process_group_id,
                    member.session_id,
                )
            })
            .collect::<Vec<_>>()
    };
    if identity_keys(first) != identity_keys(second) {
        return LinuxProcessGroupLiveness::Unknown;
    }
    if first.is_empty() {
        return LinuxProcessGroupLiveness::Exited;
    }
    let Some(leader_identity) = leader_identity else {
        return LinuxProcessGroupLiveness::Unknown;
    };
    if leader_identity.leader_pid != process_group_id
        || leader_identity.process_group_id != process_group_id
        || leader_identity.leader_start_time_ticks == 0
        || leader_identity.session_id == 0
    {
        return LinuxProcessGroupLiveness::Unknown;
    }
    let Some(leader) = first
        .iter()
        .find(|member| member.process_id == leader_identity.leader_pid)
    else {
        return LinuxProcessGroupLiveness::Unknown;
    };
    if leader.start_time_ticks != leader_identity.leader_start_time_ticks
        || leader.process_group_id != leader_identity.process_group_id
        || leader.session_id != leader_identity.session_id
        || first
            .iter()
            .any(|member| member.session_id != leader_identity.session_id)
    {
        return LinuxProcessGroupLiveness::Unknown;
    }
    if first
        .iter()
        .chain(second.iter())
        .any(|member| !matches!(member.state, 'Z' | 'X' | 'x'))
    {
        LinuxProcessGroupLiveness::Active
    } else {
        LinuxProcessGroupLiveness::Exited
    }
}

#[cfg(target_os = "linux")]
pub(super) fn observe_linux_process_group_with_retries<S, V, W, N>(
    process_group_id: u32,
    leader_identity: Option<&ProcessGroupLeaderIdentity>,
    total_deadline: Instant,
    mut scan_once: S,
    mut validate_attempt: V,
    mut wait: W,
    mut now: N,
) -> Result<LinuxProcessGroupLiveness, String>
where
    S: FnMut(Instant) -> Result<Vec<LinuxProcessGroupMember>, LinuxProcessGroupScanError>,
    V: FnMut() -> Result<(), String>,
    W: FnMut(Duration),
    N: FnMut() -> Instant,
{
    let deadline_error = "process-group observation exceeded its total deadline";
    for attempt_index in 0..MAX_LINUX_PROC_GROUP_SCAN_ATTEMPTS {
        if now() >= total_deadline {
            return Err(deadline_error.into());
        }
        validate_attempt()?;
        if now() >= total_deadline {
            return Err(deadline_error.into());
        }

        let first_scan_deadline = (now() + MAX_LINUX_PROC_SCAN_DURATION).min(total_deadline);
        let first_result = scan_once(first_scan_deadline);
        trace_linux_group_scan(process_group_id, attempt_index, "first", &first_result);
        if now() >= total_deadline {
            validate_attempt()?;
            return Err(deadline_error.into());
        }
        let first = match first_result {
            Ok(members) => members,
            Err(error) => {
                validate_attempt()?;
                if now() >= total_deadline {
                    return Err(deadline_error.into());
                }
                match error {
                    LinuxProcessGroupScanError::StatEntryDisappeared { .. }
                        if attempt_index + 1 < MAX_LINUX_PROC_GROUP_SCAN_ATTEMPTS =>
                    {
                        continue;
                    }
                    error => return Err(error.to_string()),
                }
            }
        };

        if total_deadline.saturating_duration_since(now()) < LINUX_PROC_STABILITY_DELAY {
            validate_attempt()?;
            return Err(deadline_error.into());
        }
        wait(LINUX_PROC_STABILITY_DELAY);
        if now() >= total_deadline {
            validate_attempt()?;
            return Err(deadline_error.into());
        }

        let second_scan_deadline = (now() + MAX_LINUX_PROC_SCAN_DURATION).min(total_deadline);
        let second_result = scan_once(second_scan_deadline);
        trace_linux_group_scan(process_group_id, attempt_index, "second", &second_result);
        if now() >= total_deadline {
            validate_attempt()?;
            return Err(deadline_error.into());
        }
        let second = match second_result {
            Ok(members) => members,
            Err(error) => {
                validate_attempt()?;
                if now() >= total_deadline {
                    return Err(deadline_error.into());
                }
                match error {
                    LinuxProcessGroupScanError::StatEntryDisappeared { .. }
                        if attempt_index + 1 < MAX_LINUX_PROC_GROUP_SCAN_ATTEMPTS =>
                    {
                        continue;
                    }
                    error => return Err(error.to_string()),
                }
            }
        };

        let liveness =
            classify_linux_process_group_scans(process_group_id, leader_identity, &first, &second);
        reconciliation_trace(&format!(
            "stage=group_classification pgid={process_group_id} attempt={} leader={leader_identity:?} liveness={liveness:?}",
            attempt_index + 1
        ));
        validate_attempt()?;
        if now() >= total_deadline {
            return Err(deadline_error.into());
        }
        return match liveness {
            LinuxProcessGroupLiveness::Unknown => {
                Err("paired process-group member set or leader identity is inconsistent".into())
            }
            LinuxProcessGroupLiveness::Active | LinuxProcessGroupLiveness::Exited => Ok(liveness),
        };
    }
    Err("process-group observation exhausted its retry budget".into())
}

#[cfg(target_os = "linux")]
pub(super) fn attempt_file_bytes(state_dir: &Path, attempt_id: &str) -> Result<Vec<u8>, String> {
    let path = attempt_record_path(state_dir, attempt_id);
    let metadata = fs::symlink_metadata(&path).map_err(|error| error.to_string())?;
    if metadata.file_type().is_symlink() || !metadata.file_type().is_file() {
        return Err("composition attempt is not a regular non-symlink file".into());
    }
    fs::read(&path).map_err(|error| error.to_string())
}

#[cfg(target_os = "linux")]
#[cfg(test)]
pub(super) fn verifier_process_using_worktree_for_test_pid(
    worktree: &Path,
    expected_pid: u32,
) -> Result<Option<u32>, String> {
    verifier_process_using_worktree_with_filter(worktree, |process_id| process_id == expected_pid)
}

#[cfg(target_os = "linux")]
pub(super) fn verifier_process_using_worktree_with_filter(
    worktree: &Path,
    include_process: impl Fn(u32) -> bool,
) -> Result<Option<u32>, String> {
    use std::os::unix::fs::MetadataExt;

    let worktree = fs::canonicalize(worktree).map_err(|error| error.to_string())?;
    let caller_ancestors = linux_process_ancestor_ids(Path::new("/proc"), std::process::id())?;
    let private_created_at = private_worktree_created_at_unix_nanos(&worktree);
    let proc_entries = fs::read_dir("/proc").map_err(|error| error.to_string())?;
    'processes: for entry in proc_entries {
        let entry = entry.map_err(|error| error.to_string())?;
        let Some(process_id) = entry
            .file_name()
            .to_str()
            .and_then(|name| name.parse::<u32>().ok())
        else {
            continue;
        };
        if !include_process(process_id) {
            continue;
        }
        if process_id == std::process::id() || caller_ancestors.contains(&process_id) {
            continue;
        }
        let process_dir = entry.path();
        let metadata = match fs::metadata(&process_dir) {
            Ok(metadata) if metadata.uid() == unsafe { libc::getuid() } => metadata,
            Ok(_) => continue,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => {
                let identity_before =
                    Err("process identity was not observed before metadata".into());
                return Err(linux_process_observation_error(
                    Path::new("/proc"),
                    process_id,
                    None,
                    "procfs.process-metadata",
                    &error,
                    &identity_before,
                ));
            }
        };
        let process_uid = metadata.uid();
        let identity_before = read_linux_process_identity(Path::new("/proc"), process_id);
        let cwd = process_dir.join("cwd");
        match fs::read_link(&cwd) {
            Ok(path) if path_is_within(&worktree, &path) => return Ok(Some(process_id)),
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
                if private_created_at.is_some_and(|created_at| {
                    linux_process_started_before(Path::new("/proc"), process_id, created_at)
                        .unwrap_or(false)
                }) {
                    continue 'processes;
                }
                return Err(linux_process_observation_error(
                    Path::new("/proc"),
                    process_id,
                    Some(process_uid),
                    "procfs.cwd",
                    &error,
                    &identity_before,
                ));
            }
            Err(error) => {
                return Err(linux_process_observation_error(
                    Path::new("/proc"),
                    process_id,
                    Some(process_uid),
                    "procfs.cwd",
                    &error,
                    &identity_before,
                ));
            }
        }
        let descriptors = process_dir.join("fd");
        let descriptors = match fs::read_dir(&descriptors) {
            Ok(descriptors) => descriptors,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
                if private_created_at.is_some_and(|created_at| {
                    linux_process_started_before(Path::new("/proc"), process_id, created_at)
                        .unwrap_or(false)
                }) {
                    continue 'processes;
                }
                return Err(linux_process_observation_error(
                    Path::new("/proc"),
                    process_id,
                    Some(process_uid),
                    "procfs.fd-directory",
                    &error,
                    &identity_before,
                ));
            }
            Err(error) => {
                return Err(linux_process_observation_error(
                    Path::new("/proc"),
                    process_id,
                    Some(process_uid),
                    "procfs.fd-directory",
                    &error,
                    &identity_before,
                ));
            }
        };
        for descriptor in descriptors {
            let descriptor = descriptor.map_err(|error| {
                linux_process_observation_error(
                    Path::new("/proc"),
                    process_id,
                    Some(process_uid),
                    "procfs.fd-entry",
                    &error,
                    &identity_before,
                )
            })?;
            let descriptor_name = descriptor.file_name();
            let descriptor_phase =
                format!("procfs.fd-target:{}", descriptor_name.to_string_lossy());
            match fs::read_link(descriptor.path()) {
                Ok(path) if path_is_within(&worktree, &path) => return Ok(Some(process_id)),
                Ok(_) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
                    if private_created_at.is_some_and(|created_at| {
                        linux_process_started_before(Path::new("/proc"), process_id, created_at)
                            .unwrap_or(false)
                    }) {
                        continue 'processes;
                    }
                    return Err(linux_process_observation_error(
                        Path::new("/proc"),
                        process_id,
                        Some(process_uid),
                        &descriptor_phase,
                        &error,
                        &identity_before,
                    ));
                }
                Err(error) => {
                    return Err(linux_process_observation_error(
                        Path::new("/proc"),
                        process_id,
                        Some(process_uid),
                        &descriptor_phase,
                        &error,
                        &identity_before,
                    ));
                }
            }
        }
    }
    Ok(None)
}

#[cfg(target_os = "linux")]
pub(super) fn read_linux_process_identity(
    proc_root: &Path,
    process_id: u32,
) -> Result<LinuxProcessGroupMember, String> {
    let stat_path = proc_root.join(process_id.to_string()).join("stat");
    let stat = fs::read_to_string(&stat_path).map_err(|error| {
        let errno = error
            .raw_os_error()
            .map_or_else(|| "unknown".to_owned(), |value| value.to_string());
        format!(
            "identity stat read failed error_kind={:?} errno={errno}: {error}",
            error.kind()
        )
    })?;
    parse_linux_process_stat(process_id, &stat)
        .map_err(|error| format!("identity stat parse failed: {error}"))
}

#[cfg(target_os = "linux")]
pub(super) fn linux_process_identity_matches(
    before: &LinuxProcessGroupMember,
    after: &LinuxProcessGroupMember,
) -> bool {
    before.process_id == after.process_id
        && before.start_time_ticks == after.start_time_ticks
        && before.process_group_id == after.process_group_id
        && before.session_id == after.session_id
}

#[cfg(target_os = "linux")]
pub(super) fn render_linux_process_identity(
    identity: &Result<LinuxProcessGroupMember, String>,
) -> String {
    match identity {
        Ok(identity) => format!(
            "observed(pid={},starttime_ticks={},pgid={},sid={},state={})",
            identity.process_id,
            identity.start_time_ticks,
            identity.process_group_id,
            identity.session_id,
            identity.state
        ),
        Err(error) => format!("unknown({error})"),
    }
}

#[cfg(target_os = "linux")]
pub(super) fn linux_process_observation_error(
    proc_root: &Path,
    process_id: u32,
    process_uid: Option<u32>,
    phase: &str,
    error: &std::io::Error,
    identity_before: &Result<LinuxProcessGroupMember, String>,
) -> String {
    let identity_after = read_linux_process_identity(proc_root, process_id);
    let identity_state = match (identity_before, &identity_after) {
        (Ok(before), Ok(after)) if linux_process_identity_matches(before, after) => "observed",
        _ => "unknown",
    };
    let errno = error
        .raw_os_error()
        .map_or_else(|| "unknown".to_owned(), |value| value.to_string());
    let legacy_area = match phase {
        "procfs.cwd" => " working directory",
        "procfs.fd-directory" => " file descriptors",
        phase if phase.starts_with("procfs.fd-target:") => " open files",
        _ => "",
    };
    format!(
        "cannot inspect process pid={process_id} filter_uid={process_uid:?} phase={phase} error_kind={:?} errno={errno} identity_state={identity_state} identity_before={} identity_after={} message={error}{legacy_area}",
        error.kind(),
        render_linux_process_identity(identity_before),
        render_linux_process_identity(&identity_after),
    )
}

#[cfg(target_os = "linux")]
pub(super) fn private_worktree_created_at_unix_nanos(worktree: &Path) -> Option<u128> {
    if worktree.file_name()?.to_str()? != "composition" {
        return None;
    }
    let parent_name = worktree.parent()?.file_name()?.to_str()?;
    let suffix = parent_name.strip_prefix("ai-cockpit-composition-")?;
    let mut components = suffix.split('-');
    components.next()?.parse::<u32>().ok()?;
    let created_at = components.next()?.parse::<u128>().ok()?;
    components.next()?.parse::<u64>().ok()?;
    components.next().is_none().then_some(created_at)
}

#[cfg(target_os = "linux")]
pub(super) fn linux_process_started_before(
    proc_root: &Path,
    process_id: u32,
    private_created_at_unix_nanos: u128,
) -> Result<bool, String> {
    let stat_path = proc_root.join(process_id.to_string()).join("stat");
    let stat = match fs::read_to_string(&stat_path) {
        Ok(stat) => stat,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(true),
        Err(error) => return Err(error.to_string()),
    };
    let command_end = stat
        .rfind(')')
        .ok_or_else(|| format!("cannot inspect process {process_id} start identity"))?;
    let start_ticks = stat[command_end + 1..]
        .split_whitespace()
        .nth(19)
        .and_then(|value| value.parse::<u128>().ok())
        .ok_or_else(|| format!("cannot inspect process {process_id} start time"))?;
    let boot_time_seconds = fs::read_to_string(proc_root.join("stat"))
        .map_err(|error| error.to_string())?
        .lines()
        .find_map(|line| line.strip_prefix("btime "))
        .and_then(|value| value.parse::<u128>().ok())
        .ok_or_else(|| "cannot inspect Linux boot time".to_owned())?;
    let ticks_per_second = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
    if ticks_per_second <= 0 {
        return Err("cannot inspect Linux process clock-tick rate".into());
    }
    let process_started_at = boot_time_seconds
        .saturating_mul(1_000_000_000)
        .saturating_add(start_ticks.saturating_mul(1_000_000_000) / ticks_per_second as u128);
    Ok(process_started_at.saturating_add(2_000_000_000) < private_created_at_unix_nanos)
}

#[cfg(target_os = "linux")]
pub(super) fn linux_process_ancestor_ids(
    proc_root: &Path,
    process_id: u32,
) -> Result<BTreeSet<u32>, String> {
    let mut ancestors = BTreeSet::new();
    let mut current = process_id;
    loop {
        let status_path = proc_root.join(current.to_string()).join("status");
        let status = match fs::read_to_string(&status_path) {
            Ok(status) => status,
            Err(error) if current != process_id && error.kind() == std::io::ErrorKind::NotFound => {
                break;
            }
            Err(error) => return Err(error.to_string()),
        };
        let parent = status
            .lines()
            .find_map(|line| {
                line.strip_prefix("PPid:")
                    .and_then(|value| value.trim().parse::<u32>().ok())
            })
            .ok_or_else(|| format!("cannot inspect process {current} parent identity"))?;
        if parent == 0 || parent == current || !ancestors.insert(parent) {
            break;
        }
        current = parent;
    }
    Ok(ancestors)
}

#[cfg(target_os = "macos")]
pub(super) fn verifier_process_using_worktree(worktree: &Path) -> Result<Option<u32>, String> {
    let worktree = fs::canonicalize(worktree).map_err(|error| error.to_string())?;
    let user_id = unsafe { libc::getuid() }.to_string();
    let mut command = Command::new("/usr/sbin/lsof");
    command
        .args(["-nP", "-Fpn", "-a", "-u", &user_id, "+D"])
        .arg(&worktree);
    observe_lsof_with_bounded_retry(&worktree, Duration::from_secs(10), |remaining| {
        capture_worktree_query(&mut command, remaining)
    })
}

#[cfg(any(target_os = "macos", all(test, unix)))]
pub(super) fn observe_lsof_with_bounded_retry(
    worktree: &Path,
    timeout: Duration,
    mut query: impl FnMut(Duration) -> Result<std::process::Output, String>,
) -> Result<Option<u32>, String> {
    let deadline = Instant::now() + timeout;
    for attempt in 0..3 {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err("lsof observation deadline exhausted".into());
        }
        let output = query(remaining)?;
        let result = inspect_lsof_worktree_output(worktree, &output);
        let partial_status = output.status.code() == Some(1)
            && !output.stdout.is_empty()
            && output.stderr.is_empty();
        if !partial_status || attempt == 2 {
            return result;
        }
        let pause = Duration::from_millis(50);
        if deadline.saturating_duration_since(Instant::now()) <= pause {
            return result;
        }
        std::thread::sleep(pause);
    }
    unreachable!("bounded lsof observation")
}

#[cfg(any(target_os = "macos", all(test, target_os = "linux")))]
pub(super) fn capture_worktree_query(
    command: &mut Command,
    timeout: Duration,
) -> Result<std::process::Output, String> {
    capture_worktree_query_with_reaper(command, timeout, |child| child.try_wait())
}

#[cfg(any(target_os = "macos", all(test, target_os = "linux")))]
pub(super) fn capture_worktree_query_with_reaper(
    command: &mut Command,
    timeout: Duration,
    mut reap: impl FnMut(&mut std::process::Child) -> std::io::Result<Option<std::process::ExitStatus>>,
) -> Result<std::process::Output, String> {
    use std::os::unix::process::CommandExt;
    use std::process::Stdio;

    let deadline = Instant::now() + timeout;
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .spawn()
        .map_err(|error| format!("cannot start open-worktree query: {error}"))?;
    let child_id = child.id() as libc::pid_t;
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let mut remaining_budget = MAX_OUTPUT_BYTES;
    let mut stdout_closed = false;
    let mut stderr_closed = false;
    let mut owns_child = true;
    let execution = (|| {
        nonblocking_worktree_query_pipe(child.stdout.as_ref())?;
        nonblocking_worktree_query_pipe(child.stderr.as_ref())?;
        loop {
            drain_worktree_query_pipe(
                child.stdout.as_mut(),
                &mut stdout,
                &mut stdout_closed,
                &mut remaining_budget,
            )?;
            drain_worktree_query_pipe(
                child.stderr.as_mut(),
                &mut stderr,
                &mut stderr_closed,
                &mut remaining_budget,
            )?;
            if Instant::now() >= deadline {
                return Err("open-worktree query exceeded its execution deadline".to_owned());
            }
            let mut observed: libc::siginfo_t = unsafe { std::mem::zeroed() };
            let result = unsafe {
                libc::waitid(
                    libc::P_PID,
                    child_id as libc::id_t,
                    &mut observed,
                    libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
                )
            };
            if result < 0 {
                let error = std::io::Error::last_os_error();
                if error.kind() == std::io::ErrorKind::Interrupted {
                    continue;
                }
                if error.raw_os_error() == Some(libc::ECHILD) {
                    owns_child = false;
                }
                return Err(format!("cannot observe owned open-worktree query: {error}"));
            }
            if unsafe { observed.si_pid() } == child_id && stdout_closed && stderr_closed {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    })();
    let primary_failure = execution.err();
    let capture_cancelled = primary_failure.is_some();
    if capture_cancelled {
        drop(child.stdout.take());
        drop(child.stderr.take());
    }
    let mut cleanup_errors = Vec::new();
    let mut group_signal = "not_requested".to_owned();
    let mut child_signal = "not_requested".to_owned();
    if owns_child && primary_failure.is_some() {
        let killed = unsafe { libc::kill(-child_id, libc::SIGKILL) };
        if killed == 0 {
            group_signal = "SIGKILL_request_accepted".into();
        } else {
            let error = std::io::Error::last_os_error();
            group_signal = format!("SIGKILL_request_error({error})");
            if error.raw_os_error() != Some(libc::ESRCH) {
                cleanup_errors.push(format!("terminate owned query group: {error}"));
            }
        }
        match child.kill() {
            Ok(()) => child_signal = "SIGKILL_request_accepted".into(),
            Err(error) => {
                child_signal = format!("SIGKILL_request_error({error})");
                if error.raw_os_error() != Some(libc::ESRCH) {
                    cleanup_errors.push(format!("terminate owned query child: {error}"));
                }
            }
        }
    }
    let cleanup_deadline = Instant::now() + Duration::from_millis(250);
    let mut status = None;
    loop {
        match reap(&mut child) {
            Ok(Some(observed)) => {
                status = Some(observed);
                break;
            }
            Ok(None) => {}
            Err(error) => {
                cleanup_errors.push(format!("reap owned query child: {error}"));
                break;
            }
        }
        if Instant::now() >= cleanup_deadline {
            cleanup_errors.push("owned query child was not reaped before cleanup deadline".into());
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    if primary_failure.is_some() || !cleanup_errors.is_empty() {
        return Err(format!(
            "primary={}; cleanup: ownedChild={child_id}, ownedProcessGroup={child_id}, ownershipHeld={owns_child}, reaped={}, stdoutNaturalEof={stdout_closed}, stderrNaturalEof={stderr_closed}, captureCancelled={capture_cancelled}, groupSignal={group_signal}, childSignal={child_signal}, errors=[{}]",
            primary_failure.as_deref().unwrap_or("none"),
            status.is_some(),
            cleanup_errors.join("; ")
        ));
    }
    let status = status.ok_or("open-worktree query has no complete exit observation")?;
    Ok(std::process::Output {
        status,
        stdout,
        stderr,
    })
}

#[cfg(any(target_os = "macos", all(test, target_os = "linux")))]
pub(super) fn nonblocking_worktree_query_pipe(
    pipe: Option<&impl std::os::fd::AsRawFd>,
) -> Result<(), String> {
    let pipe = pipe.ok_or("open-worktree query capture pipe is missing")?;
    let descriptor = pipe.as_raw_fd();
    let flags = unsafe { libc::fcntl(descriptor, libc::F_GETFL) };
    if flags < 0 || unsafe { libc::fcntl(descriptor, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0
    {
        return Err(format!(
            "cannot configure bounded open-worktree query capture: {}",
            std::io::Error::last_os_error()
        ));
    }
    Ok(())
}

#[cfg(any(target_os = "macos", all(test, target_os = "linux")))]
pub(super) fn drain_worktree_query_pipe(
    pipe: Option<&mut impl std::io::Read>,
    bytes: &mut Vec<u8>,
    complete: &mut bool,
    remaining_budget: &mut usize,
) -> Result<(), String> {
    if *complete {
        return Ok(());
    }
    let pipe = pipe.ok_or("open-worktree query capture pipe is missing")?;
    let mut buffer = [0_u8; 8192];
    for _ in 0..8 {
        match pipe.read(&mut buffer) {
            Ok(0) => {
                *complete = true;
                return Ok(());
            }
            Ok(count) if count > *remaining_budget => {
                return Err("open-worktree query exceeded its capture limit".into());
            }
            Ok(count) => {
                bytes.extend_from_slice(&buffer[..count]);
                *remaining_budget -= count;
            }
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted
                ) =>
            {
                return Ok(());
            }
            Err(error) => {
                return Err(format!(
                    "cannot capture open-worktree query output: {error}"
                ));
            }
        }
    }
    Ok(())
}

#[cfg(any(target_os = "macos", all(test, unix)))]
pub(super) fn inspect_lsof_worktree_output(
    worktree: &Path,
    output: &std::process::Output,
) -> Result<Option<u32>, String> {
    if !output.stderr.is_empty() {
        return Err(format!(
            "lsof observation has diagnostics: {}",
            bounded(&String::from_utf8_lossy(&output.stderr))
        ));
    }
    if !output.status.success() {
        if output.status.code() == Some(1) && output.stdout.is_empty() {
            return Ok(None);
        }
        return Err(format!(
            "lsof exited with status {:?}",
            output.status.code()
        ));
    }
    if output.stdout.len() > MAX_OUTPUT_BYTES {
        return Err("lsof listing exceeds the observation limit".into());
    }
    let stdout = std::str::from_utf8(&output.stdout)
        .map_err(|_| "lsof output is not valid UTF-8".to_owned())?;
    if stdout.is_empty()
        || !stdout.ends_with('\n')
        || stdout
            .chars()
            .any(|character| character.is_control() && character != '\n')
    {
        return Err("lsof listing has incomplete or invalid field framing".into());
    }
    let mut process_id = None;
    let mut process_has_name = false;
    let mut descriptor_needs_name = false;
    let mut reference = None;
    for line in stdout.split_terminator('\n') {
        if let Some(value) = line.strip_prefix('p') {
            if process_id.is_some() && (!process_has_name || descriptor_needs_name) {
                return Err("lsof process has an incomplete file observation".into());
            }
            process_id = Some(
                value
                    .parse::<u32>()
                    .ok()
                    .filter(|process_id| {
                        *process_id > 0
                            && i32::try_from(*process_id).is_ok()
                            && process_id.to_string() == value
                    })
                    .ok_or_else(|| "lsof returned an invalid process identity".to_owned())?,
            );
            process_has_name = false;
            descriptor_needs_name = false;
        } else if let Some(value) = line.strip_prefix('f') {
            if process_id.is_none() || value.is_empty() || descriptor_needs_name {
                return Err("lsof returned an incomplete descriptor observation".into());
            }
            descriptor_needs_name = true;
        } else if let Some(value) = line.strip_prefix('n') {
            let Some(process_id) = process_id else {
                return Err("lsof returned a file name without a process identity".into());
            };
            if value.is_empty() || value.contains('\\') || !Path::new(value).is_absolute() {
                return Err("lsof returned an unobservable file name".into());
            }
            process_has_name = true;
            descriptor_needs_name = false;
            if path_is_within(worktree, Path::new(value)) && reference.is_none() {
                reference = Some(process_id);
            }
        } else {
            return Err("lsof returned an unexpected field".into());
        }
    }
    if process_id.is_none() || !process_has_name || descriptor_needs_name {
        return Err("lsof listing ends with an incomplete process or file observation".into());
    }
    Ok(reference)
}

#[cfg(all(unix, not(any(target_os = "linux", target_os = "macos"))))]
pub(super) fn verifier_process_using_worktree(_worktree: &Path) -> Result<Option<u32>, String> {
    Err("process working-directory inspection is unsupported on this Unix platform".into())
}

#[cfg(windows)]
pub(super) fn verifier_process_using_worktree(_worktree: &Path) -> Result<Option<u32>, String> {
    Ok(None)
}

#[cfg(not(any(unix, windows)))]
pub(super) fn verifier_process_using_worktree(_worktree: &Path) -> Result<Option<u32>, String> {
    Err("process working-directory inspection is unsupported on this platform".into())
}

pub(super) fn path_is_within(root: &Path, candidate: &Path) -> bool {
    let candidate = candidate.to_string_lossy();
    let candidate = candidate.strip_suffix(" (deleted)").unwrap_or(&candidate);
    let candidate = Path::new(candidate);
    #[cfg(windows)]
    {
        let mut candidate_components = candidate.components();
        root.components().all(|root_component| {
            candidate_components
                .next()
                .is_some_and(|candidate_component| {
                    windows_components_equal(root_component, candidate_component)
                })
        })
    }
    #[cfg(not(windows))]
    {
        candidate.starts_with(root)
    }
}

#[cfg(windows)]
pub(super) fn windows_components_equal(
    left: std::path::Component<'_>,
    right: std::path::Component<'_>,
) -> bool {
    match (left, right) {
        (std::path::Component::Prefix(left), std::path::Component::Prefix(right)) => {
            windows_os_str_eq_ignore_case(left.as_os_str(), right.as_os_str())
        }
        (std::path::Component::RootDir, std::path::Component::RootDir)
        | (std::path::Component::CurDir, std::path::Component::CurDir)
        | (std::path::Component::ParentDir, std::path::Component::ParentDir) => true,
        (std::path::Component::Normal(left), std::path::Component::Normal(right)) => {
            windows_os_str_eq_ignore_case(left, right)
        }
        _ => false,
    }
}

#[cfg(windows)]
pub(super) fn windows_os_str_eq_ignore_case(
    left: &std::ffi::OsStr,
    right: &std::ffi::OsStr,
) -> bool {
    use std::os::windows::ffi::OsStrExt;

    let left = left.encode_wide().collect::<Vec<_>>();
    let right = right.encode_wide().collect::<Vec<_>>();
    if left.len() > i32::MAX as usize || right.len() > i32::MAX as usize {
        return false;
    }
    unsafe {
        compare_string_ordinal(
            left.as_ptr(),
            left.len() as i32,
            right.as_ptr(),
            right.len() as i32,
            1,
        ) == 2
    }
}

#[cfg(windows)]
pub(super) fn process_group_is_alive(process_group_id: u32) -> bool {
    process_is_alive(process_group_id)
}

#[cfg(not(any(unix, windows)))]
pub(super) fn process_group_is_alive(_process_group_id: u32) -> bool {
    true
}
