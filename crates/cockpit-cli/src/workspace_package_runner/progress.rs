use super::{COVERAGE_PATH, WORKSPACE_PACKAGE_GATE_ID};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    io::Read,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Instant,
};

mod case_steps;
mod cleanup_phase;
mod libtest;

pub(crate) use case_steps::CaseStepObservation;
pub(crate) use cleanup_phase::ReportedCleanupPhase;
pub(super) use cleanup_phase::cleanup_diagnostic;
pub(crate) use libtest::ActivationIoFailure;

#[cfg(target_os = "linux")]
pub(crate) const DIAGNOSTIC_REVISION: &str = "AI_COCKPIT_OWNED_WORKSPACE_PROGRESS_REVISION";
#[cfg(target_os = "linux")]
pub(crate) const DIAGNOSTIC_PROGRESS: &str = "workspace-progress.json";

#[cfg(target_os = "linux")]
pub(crate) fn diagnostic_snapshot(
    path: &Path,
    revision: &str,
) -> Result<serde_json::Value, &'static str> {
    use std::os::unix::fs::OpenOptionsExt;
    const LIMIT: u64 = 256 * 1024;
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW)
        .open(path)
        .map_err(|err| {
            if err.kind() == std::io::ErrorKind::NotFound {
                "snapshot_absent"
            } else {
                "snapshot_open"
            }
        })?;
    let metadata = file.metadata().map_err(|_| "snapshot_metadata")?;
    if !metadata.is_file() || metadata.len() > LIMIT {
        return Err("snapshot_bounds");
    }
    let mut bytes = Vec::new();
    file.take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "snapshot_read")?;
    if bytes.len() as u64 != metadata.len() {
        return Err("snapshot_length");
    }
    let snapshot: OwnedProgressSnapshot =
        serde_json::from_slice(&bytes).map_err(|_| "snapshot_decode")?;
    diagnostic_counts(&snapshot, revision).ok_or("snapshot_binding")
}

#[cfg(target_os = "linux")]
fn diagnostic_counts(
    snapshot: &OwnedProgressSnapshot,
    revision: &str,
) -> Option<serde_json::Value> {
    if snapshot.schema_version != 2
        || snapshot.kind != "workspace_package_progress_diagnostic"
        || snapshot.tested_revision != revision
        || snapshot.complete
        || snapshot.groups.is_empty()
        || snapshot.groups.len() > MAX_GROUPS
    {
        return None;
    }
    let (mut not_started, mut running, mut stopped) = (0, 0, 0);
    let mut running_ids = Vec::new();
    for (id, group) in &snapshot.groups {
        if !super::owned_failure::valid_id(id) {
            return None;
        }
        match (
            group.phase,
            group.started_at_ms,
            group.stopped_at_ms,
            group.duration_ms,
        ) {
            (GroupPhase::NotStarted, None, None, None) => not_started += 1,
            (GroupPhase::Running, Some(start), None, None) if start <= snapshot.sampled_at_ms => {
                running += 1;
                if running_ids.len() < 8 {
                    running_ids.push(id);
                }
            }
            (GroupPhase::Stopped, Some(start), Some(stop), Some(duration))
                if stop <= snapshot.sampled_at_ms && stop.checked_sub(start) == Some(duration) =>
            {
                stopped += 1
            }
            _ => return None,
        }
    }
    Some(
        serde_json::json!({"notStarted":not_started, "running":running, "stopped":stopped,
        "runningIds":running_ids, "sampledAtMs":snapshot.sampled_at_ms, "complete":false}),
    )
}

const PATH: &str = "target/repository-gate-diagnostics/workspace-package-progress.log";
const OBSERVER_TIMING_GROUP: &str = "cockpit-cli/test/collaboration_scenario_matrix";
const DIAGNOSTIC_TIMING_LIMIT_MS: u64 =
    match cockpit_protocol::MAX_VERIFICATION_TIMEOUT_SECONDS.checked_mul(1000) {
        Some(milliseconds) => milliseconds,
        None => panic!("verification timeout milliseconds overflow"),
    };
const MAX_GROUPS: usize = 512;
const MAX_ID_BYTES: usize = 192;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum GroupPhase {
    NotStarted,
    Running,
    Stopped,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct GroupProgress {
    phase: GroupPhase,
    started_at_ms: Option<u128>,
    stopped_at_ms: Option<u128>,
    duration_ms: Option<u128>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reported_cargo_phases: Option<ReportedCargoPhases>,
}

#[cfg(any(target_os = "linux", all(unix, test)))]
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct OwnedProgressSnapshot {
    schema_version: u32,
    kind: String,
    tested_revision: String,
    complete: bool,
    sampled_at_ms: u128,
    groups: BTreeMap<String, GroupProgress>,
}

#[cfg(any(target_os = "linux", all(unix, test)))]
pub(crate) fn publish_owned_snapshot(
    private_source: &Path,
    reporting_source: &Path,
    revision: &str,
) -> anyhow::Result<bool> {
    use anyhow::{Context, ensure};
    const MAX_DIAGNOSTIC_BYTES: u64 = 256 * 1024;
    ensure!(
        private_source != reporting_source,
        "ordinary Workspace diagnostics require distinct sources"
    );
    let Some(file) = open_owned_snapshot(private_source)? else {
        return Ok(false);
    };
    let metadata = file.metadata()?;
    ensure!(
        metadata.is_file() && metadata.len() <= MAX_DIAGNOSTIC_BYTES,
        "owned Workspace progress exceeded its byte limit"
    );
    let mut bytes = Vec::new();
    file.take(MAX_DIAGNOSTIC_BYTES + 1)
        .read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 == metadata.len(),
        "owned Workspace progress changed during observation"
    );
    let snapshot: OwnedProgressSnapshot =
        serde_json::from_slice(&bytes).context("parse owned Workspace progress")?;
    ensure!(
        snapshot.schema_version == 2
            && snapshot.kind == "workspace_package_progress_diagnostic"
            && snapshot.tested_revision == revision
            && !snapshot.complete
            && !snapshot.groups.is_empty()
            && snapshot.groups.len() <= MAX_GROUPS
            && snapshot.groups.iter().all(|(id, row)| {
                super::owned_failure::valid_id(id)
                    && match (
                        row.phase,
                        row.started_at_ms,
                        row.stopped_at_ms,
                        row.duration_ms,
                    ) {
                        (GroupPhase::NotStarted, None, None, None) => {
                            row.reported_cargo_phases.is_none()
                        }
                        (GroupPhase::Running, Some(start), None, None) => {
                            start <= snapshot.sampled_at_ms && row.reported_cargo_phases.is_none()
                        }
                        (GroupPhase::Stopped, Some(start), Some(end), Some(duration)) => {
                            end <= snapshot.sampled_at_ms
                                && end.checked_sub(start) == Some(duration)
                                && row.reported_cargo_phases.as_ref().is_none_or(|phases| {
                                    phases
                                        .reported_unfinished_test
                                        .as_deref()
                                        .is_none_or(libtest::valid_case_name)
                                        && phases.process_observer_lock.as_ref().is_none_or(
                                            |wait| id == OBSERVER_TIMING_GROUP && wait.bounded(),
                                        )
                                        && phases.reported_finalization_work.as_ref().is_none_or(
                                            |work| {
                                                phases.reported_unfinished_test.as_deref()
                                                    == Some(libtest::FINALIZATION_TEST)
                                                    && libtest::valid_finalization_case(&work.case)
                                                    && libtest::valid_finalization_operation(
                                                        &work.operation,
                                                    )
                                            },
                                        )
                                })
                        }
                        _ => false,
                    }
            }),
        "owned Workspace progress did not match its bounded diagnostic contract"
    );
    let destination =
        crate::local_repository_gates::resolve_target_output(reporting_source, Path::new(PATH))?;
    crate::local_repository_gates::write_json_atomically(
        &destination,
        &serde_json::to_value(snapshot)?,
    )?;
    Ok(true)
}

#[cfg(any(target_os = "linux", all(unix, test)))]
fn open_owned_snapshot(private_source: &Path) -> anyhow::Result<Option<std::fs::File>> {
    use rustix::{
        fs::{CWD, Mode, OFlags, openat},
        io::Errno,
    };

    let open_dir = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC | OFlags::NOFOLLOW;
    let mut current = openat(CWD, private_source, open_dir, Mode::empty())?;
    let mut parts = PATH.split('/').peekable();
    while let Some(part) = parts.next() {
        let flags = if parts.peek().is_some() {
            open_dir
        } else {
            OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK
        };
        current = match openat(&current, part, flags, Mode::empty()) {
            Ok(descriptor) => descriptor,
            Err(Errno::NOENT) => return Ok(None),
            Err(error) => return Err(error.into()),
        };
    }
    Ok(Some(std::fs::File::from(current)))
}

pub(super) struct Progress {
    repository: PathBuf,
    private_destination: Option<PathBuf>,
    revision: String,
    started: Instant,
    groups: Mutex<BTreeMap<String, GroupProgress>>,
}

impl Progress {
    #[cfg(target_os = "linux")]
    pub(super) fn for_diagnostic(
        repository: &Path,
        report: &Path,
        groups: impl IntoIterator<Item = String>,
    ) -> Option<Arc<Self>> {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let value = std::env::var_os(DIAGNOSTIC_REVISION)?;
        let observe = || -> Result<Arc<Self>, &'static str> {
            let revision = value.into_string().map_err(|_| "revision")?;
            let parent = rustix::process::getppid().ok_or("parent_pid")?;
            let proc = PathBuf::from(format!("/proc/{}", parent.as_raw_nonzero()));
            let own = std::fs::metadata("/proc/self/exe").map_err(|_| "self_exe")?;
            let parent_bin = std::fs::metadata(proc.join("exe")).map_err(|_| "parent_exe")?;
            if (own.dev(), own.ino()) != (parent_bin.dev(), parent_bin.ino()) {
                return Err("parent_identity");
            }
            let argv = std::fs::read(proc.join("cmdline")).map_err(|_| "parent_cmdline")?;
            if !argv.split(|&byte| byte == 0).skip(1).take(3).eq([
                b"__repository-gate-execute".as_slice(),
                b"--diagnostic-native-linux",
                b"",
            ]) {
                return Err("parent_arguments");
            }
            if revision.len() != 40 || !revision.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err("revision");
            }
            let scratch = report.parent().ok_or("report_location")?;
            if report.file_name() != Some(std::ffi::OsStr::new("workspace.json"))
                || scratch.parent() != Some(repository.join("target").as_path())
                || !scratch
                    .file_name()
                    .and_then(std::ffi::OsStr::to_str)
                    .is_some_and(|name| name.starts_with(".native-gate-diagnostic-"))
            {
                return Err("report_location");
            }
            if scratch.canonicalize().map_err(|_| "scratch_canonical")? != scratch {
                return Err("scratch_canonical");
            }
            if std::fs::symlink_metadata(scratch)
                .map_err(|_| "scratch_metadata")?
                .permissions()
                .mode()
                & 0o777
                != 0o700
            {
                return Err("scratch_mode");
            }
            let mut progress = Self::new(repository, revision, groups);
            progress.private_destination = Some(scratch.join(DIAGNOSTIC_PROGRESS));
            let progress = Arc::new(progress);
            let groups = progress.groups.lock().map_err(|_| "initial_guard")?;
            let initial = progress.write(&groups, 0);
            drop(groups);
            if !initial {
                eprintln!("workspace_live_start_v1 initial_write");
                return Ok(progress);
            }
            eprintln!("workspace_live_start_v1 admitted");
            Ok(progress)
        };
        match observe() {
            Ok(progress) => Some(progress),
            Err(reason) => {
                eprintln!("workspace_live_start_v1 {reason}");
                None
            }
        }
    }

    pub(super) fn for_hosted(
        repository: &Path,
        report: &Path,
        groups: impl IntoIterator<Item = String>,
    ) -> Option<Arc<Self>> {
        let stage = std::env::var("AI_COCKPIT_GATE_STAGE").ok()?;
        let independent_release = stage == "release"
            && std::env::var("GITHUB_EVENT_NAME").as_deref() == Ok("workflow_dispatch")
            && crate::release_native_applicability::ReleaseHost::current().is_ok_and(|host| {
                std::env::var("AI_COCKPIT_RELEASE_NATIVE_TARGET").as_deref() == Ok(host.as_target())
            })
            && std::env::var("AI_COCKPIT_GOVERNANCE_RELEASE_PLAN_DIGEST")
                .is_ok_and(|digest| digest.parse::<cockpit_core::Digest>().is_ok());
        let ordinary_linux = cfg!(target_os = "linux")
            && cockpit_verification::incremental_impact::supports_hosted_impact_stage(&stage);
        if !(independent_release || ordinary_linux)
            || std::env::var("GITHUB_ACTIONS").as_deref() != Ok("true")
            || std::env::var("AI_COCKPIT_GATE_ID").as_deref() != Ok(WORKSPACE_PACKAGE_GATE_ID)
            || !(report == Path::new(COVERAGE_PATH) || report == repository.join(COVERAGE_PATH))
        {
            return None;
        }
        let revision = std::env::var("GITHUB_SHA").ok()?;
        Self::for_owned(repository, &revision, groups)
    }

    pub(super) fn for_owned(
        repository: &Path,
        revision: &str,
        groups: impl IntoIterator<Item = String>,
    ) -> Option<Arc<Self>> {
        if !matches!(revision.len(), 40 | 64)
            || !revision.bytes().all(|byte| byte.is_ascii_hexdigit())
        {
            return None;
        }
        let progress = Self::new(repository, revision.to_owned(), groups);
        let groups = progress.groups.lock().ok()?;
        progress.write(&groups, 0);
        drop(groups);
        Some(Arc::new(progress))
    }

    fn new(repository: &Path, revision: String, groups: impl IntoIterator<Item = String>) -> Self {
        Self {
            repository: repository.to_owned(),
            private_destination: None,
            revision,
            started: Instant::now(),
            groups: Mutex::new(
                groups
                    .into_iter()
                    .filter(|id| id.len() <= MAX_ID_BYTES)
                    .take(MAX_GROUPS)
                    .map(|id| {
                        (
                            id,
                            GroupProgress {
                                phase: GroupPhase::NotStarted,
                                started_at_ms: None,
                                stopped_at_ms: None,
                                duration_ms: None,
                                reported_cargo_phases: None,
                            },
                        )
                    })
                    .collect(),
            ),
        }
    }

    pub(super) fn observe(&self, id: &str, running: bool, capture_directory: &Path) {
        if let Ok(mut groups) = self.groups.lock() {
            let sampled_at_ms = self.started.elapsed().as_millis();
            if !running
                && let Some(group) = groups.get_mut(id)
                && group.phase == GroupPhase::Running
            {
                let release = std::env::var("AI_COCKPIT_GATE_STAGE").as_deref() == Ok("release");
                let mut phases = diagnose_cargo_phases(id, capture_directory, release);
                if release {
                    let diagnostic =
                        serde_json::to_string(&phases).unwrap_or_else(|_| "null".into());
                    eprintln!("release-workspace PHASE group={id} {diagnostic}");
                }
                if diagnostic_group(id) {
                    if id != OBSERVER_TIMING_GROUP
                        && let Some(phases) = &mut phases
                    {
                        phases.process_observer_lock = None;
                    }
                    group.reported_cargo_phases = phases;
                }
            }
            self.record(&mut groups, id, running, sampled_at_ms);
        }
    }

    fn record(
        &self,
        groups: &mut BTreeMap<String, GroupProgress>,
        id: &str,
        running: bool,
        sampled_at_ms: u128,
    ) {
        let Some(group) = groups.get_mut(id) else {
            return;
        };
        match (group.phase, running, group.started_at_ms) {
            (GroupPhase::NotStarted, true, None) => {
                group.phase = GroupPhase::Running;
                group.started_at_ms = Some(sampled_at_ms);
            }
            (GroupPhase::Running, false, Some(start)) if sampled_at_ms >= start => {
                group.phase = GroupPhase::Stopped;
                group.stopped_at_ms = Some(sampled_at_ms);
                group.duration_ms = Some(sampled_at_ms - start);
            }
            _ => return,
        }
        if std::env::var("AI_COCKPIT_GATE_STAGE").as_deref() == Ok("release") {
            eprintln!(
                "release-workspace {} group={id} sampledMs={sampled_at_ms} durationMs={}",
                if running { "IN" } else { "OUT" },
                group
                    .duration_ms
                    .map_or_else(|| "-".into(), |value| value.to_string())
            );
        }
        self.write(groups, sampled_at_ms);
    }

    fn write(&self, groups: &BTreeMap<String, GroupProgress>, sampled_at_ms: u128) -> bool {
        let destination = self.private_destination.clone().map_or_else(
            || {
                crate::local_repository_gates::resolve_target_output(
                    &self.repository,
                    Path::new(PATH),
                )
            },
            Ok,
        );
        let result = destination.and_then(|path| {
            crate::local_repository_gates::write_json_atomically(
                &path,
                &serde_json::json!({
                    "schemaVersion": 2,
                    "kind": "workspace_package_progress_diagnostic",
                    "testedRevision": self.revision,
                    "complete": false,
                    "sampledAtMs": sampled_at_ms,
                    "groups": groups,
                }),
            )
        });
        if result.is_err() {
            eprintln!("Workspace test group progress diagnostic is unavailable");
        }
        result.is_ok()
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct ReportedCargoPhases {
    cargo_finished_ms: Option<u64>,
    libtest_finished_ms: Option<u64>,
    build_lock_message_count: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reported_unfinished_test: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    process_observer_lock: Option<ProcessObserverLock>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reported_finalization_work: Option<ReportedFinalizationWork>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct ReportedFinalizationWork {
    case: String,
    operation: String,
}

#[derive(Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(
    deny_unknown_fields,
    tag = "state",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
enum ProcessObserverLock {
    Waiting,
    Acquired { wait_ms: u64 },
    Failed { wait_ms: u64 },
}

impl ProcessObserverLock {
    fn bounded(&self) -> bool {
        match self {
            Self::Waiting => true,
            Self::Acquired { wait_ms } | Self::Failed { wait_ms } => {
                *wait_ms <= DIAGNOSTIC_TIMING_LIMIT_MS
            }
        }
    }
}

fn measure_observer_lock(stderr: &str) -> Option<ProcessObserverLock> {
    let mut state = None;
    for line in stderr.lines() {
        let Some(marker) = line.strip_prefix("COCKPIT_OBSERVER_LOCK:") else {
            continue;
        };
        state = match (state, marker) {
            (None, "begin") => Some(ProcessObserverLock::Waiting),
            (Some(ProcessObserverLock::Waiting), terminal) => {
                let (outcome, millis) = terminal.split_once(':')?;
                if millis.is_empty() || !millis.bytes().all(|byte| byte.is_ascii_digit()) {
                    return None;
                }
                let wait_ms = millis.parse().ok()?;
                let result = match outcome {
                    "acquired" => ProcessObserverLock::Acquired { wait_ms },
                    "failed" => ProcessObserverLock::Failed { wait_ms },
                    _ => return None,
                };
                if !result.bounded() {
                    return None;
                }
                Some(result)
            }
            _ => return None,
        };
    }
    state
}

fn diagnostic_group(id: &str) -> bool {
    matches!(
        id,
        "cockpit-cli/test/collaboration_scenario_matrix"
            | "cockpit-cli/test/contract_amendment_processes"
            | "cockpit-cli/test/repository_prechecks_regression"
            | "cockpit-cli/test/repository_manifest_source_facts"
    ) || super::amendment_partition::is_partition(id)
}

fn diagnose_cargo_phases(id: &str, root: &Path, release: bool) -> Option<ReportedCargoPhases> {
    if !release && !diagnostic_group(id) {
        return None;
    }
    let (stdout, stderr) = cockpit_verification::task_output_capture_paths(root, id);
    let stdout = read_diagnostic_stream(&stdout)?;
    let stderr = read_diagnostic_stream(&stderr)?;
    let mut phases = parse_cargo_phases(&stdout, &stderr);
    if release || id == OBSERVER_TIMING_GROUP {
        phases.process_observer_lock = measure_observer_lock(&stderr);
    }
    Some(phases)
}

fn read_diagnostic_stream(path: &Path) -> Option<String> {
    const LIMIT: u64 = 256 * 1024;
    let metadata = std::fs::symlink_metadata(path).ok()?;
    if !metadata.is_file() || metadata.len() > LIMIT {
        return None;
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 != metadata.len() {
        return None;
    }
    String::from_utf8(bytes).ok()
}

fn parse_cargo_phases(stdout: &str, stderr: &str) -> ReportedCargoPhases {
    use crate::no_warnings::strip_ansi_csi;

    let mut compile = Vec::new();
    let mut running_count = 0;
    let mut build_lock_message_count = 0;
    for raw in stderr.lines() {
        let line = strip_ansi_csi(raw);
        let line = line.trim_start();
        if line.starts_with("Finished `test` profile")
            && let Some((_, elapsed)) = line.rsplit_once(" in ")
        {
            compile.push(reported_millis(elapsed));
        } else if line.starts_with("Running ") {
            running_count += 1;
        } else if line == "Blocking waiting for file lock on build directory" {
            build_lock_message_count += 1;
        }
    }
    let libtest = stdout
        .lines()
        .filter_map(|line| {
            let line = line.strip_prefix("test result: ")?;
            let (_, elapsed) = line.rsplit_once("; finished in ")?;
            Some(reported_millis(elapsed))
        })
        .collect::<Vec<_>>();
    let unfinished = if running_count == 1 && libtest.is_empty() {
        libtest::pending_case(stdout)
    } else {
        None
    };
    let reported_finalization_work = unfinished
        .filter(|name| *name == libtest::FINALIZATION_TEST)
        .and_then(|_| libtest::pending_finalization_work(stderr))
        .map(|(case, operation)| ReportedFinalizationWork {
            case: case.to_owned(),
            operation: operation.to_owned(),
        });
    ReportedCargoPhases {
        cargo_finished_ms: if compile.len() == 1 { compile[0] } else { None },
        libtest_finished_ms: if running_count == 1 && libtest.len() == 1 {
            libtest[0]
        } else {
            None
        },
        build_lock_message_count,
        reported_unfinished_test: unfinished.map(str::to_owned),
        process_observer_lock: None,
        reported_finalization_work,
    }
}

pub(crate) const WORKSPACE_PROFILE_CASE: &str =
    "native_coverage_applies_worker_and_thread_profiles_to_the_written_report";

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
enum WorkspaceFixtureProfile {
    Serial,
    Minimum,
    EmptyEnv,
    Parallel,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum WorkspaceProfileAssertion {
    ExitStatus,
    StdoutEmpty,
    StderrEmpty,
    ReportPath,
    ReportState,
    Workers,
    TestThreads,
    GroupTimeout,
    Spawned,
    PeakConcurrency,
    Executed,
    ThreadMarker,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WorkspaceProfileFailure {
    fixture_profile: WorkspaceFixtureProfile,
    assertion: WorkspaceProfileAssertion,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    stderr: Option<WorkspaceProfileStderr>,
}

impl WorkspaceProfileFailure {
    fn checked(
        fixture_profile: WorkspaceFixtureProfile,
        assertion: WorkspaceProfileAssertion,
        stderr: Option<WorkspaceProfileStderr>,
    ) -> Option<Self> {
        if stderr.as_ref().is_some_and(|detail| {
            assertion != WorkspaceProfileAssertion::StderrEmpty || detail.bytes == 0
        }) {
            return None;
        }
        Some(Self {
            fixture_profile,
            assertion,
            stderr,
        })
    }
}

impl<'de> Deserialize<'de> for WorkspaceProfileFailure {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields, rename_all = "camelCase")]
        struct Fields {
            fixture_profile: WorkspaceFixtureProfile,
            assertion: WorkspaceProfileAssertion,
            stderr: Option<WorkspaceProfileStderr>,
        }

        let fields = Fields::deserialize(deserializer)?;
        Self::checked(fields.fixture_profile, fields.assertion, fields.stderr)
            .ok_or_else(|| serde::de::Error::custom("invalid workspace profile stderr observation"))
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct WorkspaceProfileStderr {
    kind: WorkspaceProfileStderrKind,
    bytes: u64,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum WorkspaceProfileStderrKind {
    Whitespace,
    CargoBuildLock,
    FixtureDiagnostic,
    Unknown,
}

fn workspace_profile_failure(stdout: &str, case: &str) -> Option<WorkspaceProfileFailure> {
    if case != WORKSPACE_PROFILE_CASE {
        return None;
    }
    const HEADER: &str =
        "---- native_coverage_applies_worker_and_thread_profiles_to_the_written_report stdout ----";
    let mut blocks = stdout.lines().enumerate().filter(|(_, line)| {
        line.strip_prefix("---- ")
            .and_then(|header| header.split_whitespace().next())
            == Some(case)
    });
    let (start, header) = blocks.next()?;
    if header != HEADER || blocks.next().is_some() {
        return None;
    }
    let mut markers = stdout
        .lines()
        .skip(start + 1)
        .take_while(|line| !line.starts_with("---- ") && *line != "failures:")
        .filter_map(|line| line.strip_prefix("COCKPIT_WORKSPACE_PROFILE_FAILURE:"));
    let marker = markers.next()?;
    if marker.len() > 96 || markers.next().is_some() {
        return None;
    }
    let (profile, assertion) = marker.split_once(':')?;
    let (assertion, stderr) = if let Some((assertion, details)) = assertion.split_once(':') {
        let (kind, bytes) = details.split_once(':')?;
        let kind = WorkspaceProfileStderrKind::deserialize(serde::de::value::StrDeserializer::<
            serde::de::value::Error,
        >::new(kind))
        .ok()?;
        let observed = bytes.parse::<u64>().ok()?;
        if observed.to_string() != bytes {
            return None;
        }
        (
            assertion,
            Some(WorkspaceProfileStderr {
                kind,
                bytes: observed,
            }),
        )
    } else {
        (assertion, None)
    };
    WorkspaceProfileFailure::checked(
        WorkspaceFixtureProfile::deserialize(serde::de::value::StrDeserializer::<
            serde::de::value::Error,
        >::new(profile))
        .ok()?,
        WorkspaceProfileAssertion::deserialize(serde::de::value::StrDeserializer::<
            serde::de::value::Error,
        >::new(assertion))
        .ok()?,
        stderr,
    )
}

#[test]
fn workspace_profile_stderr_publishes_only_known_kinds_and_canonical_lengths() {
    let parse = |label: &str| {
        workspace_profile_failure(
            &format!(
                "---- {WORKSPACE_PROFILE_CASE} stdout ----\nCOCKPIT_WORKSPACE_PROFILE_FAILURE:{label}\nfailures:\n"
            ),
            WORKSPACE_PROFILE_CASE,
        )
    };
    for kind in [
        "whitespace",
        "cargo_build_lock",
        "fixture_diagnostic",
        "unknown",
    ] {
        let observation = parse(&format!("serial:stderr_empty:{kind}:12")).unwrap();
        assert_eq!(
            serde_json::to_value(observation).unwrap(),
            serde_json::json!({"fixtureProfile":"serial","assertion":"stderr_empty","stderr":{"kind":kind,"bytes":12}})
        );
    }
    for label in [
        "serial:stderr_empty:unclassified_text:12",
        "serial:stderr_empty:unknown:0",
        "serial:stderr_empty:unknown:012",
        "serial:stderr_empty:unknown:12:extra",
        "serial:stdout_empty:unknown:12",
    ] {
        assert!(parse(label).is_none(), "{label}");
    }
    assert!(parse("serial:stderr_empty").unwrap().stderr.is_none());
}

#[test]
fn workspace_profile_stderr_report_readback_enforces_classification() {
    let read = |record| {
        serde_json::from_value::<FailedTestObservation>(
            serde_json::json!({"workspaceProfileFailure": record}),
        )
    };

    for record in [
        serde_json::json!({"fixtureProfile":"serial","assertion":"stderr_empty","stderr":{"kind":"unknown","bytes":12}}),
        serde_json::json!({"fixtureProfile":"serial","assertion":"stdout_empty"}),
    ] {
        let observation = read(record.clone()).unwrap();
        assert_eq!(
            serde_json::to_value(observation.workspace_profile_failure.unwrap()).unwrap(),
            record
        );
    }

    for (assertion, stderr) in [
        (
            "stdout_empty",
            serde_json::json!({"kind":"unknown","bytes":12}),
        ),
        (
            "stderr_empty",
            serde_json::json!({"kind":"unknown","bytes":0}),
        ),
        (
            "stderr_empty",
            serde_json::json!({"kind":"unclassified_text","bytes":12}),
        ),
        (
            "stderr_empty",
            serde_json::json!({"kind":"unknown","bytes":"12"}),
        ),
        (
            "stderr_empty",
            serde_json::json!({"kind":"unknown","bytes":12,"text":"fixture"}),
        ),
    ] {
        assert!(
            read(
                serde_json::json!({"fixtureProfile":"serial","assertion":assertion,"stderr":stderr})
            )
            .is_err()
        );
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct FailedTestObservation {
    pub(crate) cargo_finished_ms: Option<u64>,
    pub(crate) libtest_finished_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) reported_failed_case: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) fork_join_stage: Option<(String, u64)>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) git_identity_missing: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) cleanup_phase: Option<ReportedCleanupPhase>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) panic_position: Option<(u32, u16)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) workspace_profile_failure: Option<WorkspaceProfileFailure>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) case_step: Option<CaseStepObservation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) activation_io_failure: Option<ActivationIoFailure>,
}

pub(crate) fn failure_observation(stdout: &str, stderr: &str) -> FailedTestObservation {
    let phases = parse_cargo_phases(stdout, stderr);
    let reported_failed_case = libtest::completed_failed_case(stdout)
        .filter(|case| {
            phases.libtest_finished_ms.is_some()
                || case_steps::observe(stdout, stderr, Some(case)).is_some()
        })
        .map(str::to_owned);
    FailedTestObservation {
        cargo_finished_ms: phases.cargo_finished_ms,
        libtest_finished_ms: phases.libtest_finished_ms,
        fork_join_stage: reported_failed_case.as_deref().and_then(|case| {
            libtest::fork_join_stage(stdout, case).map(|(stage, ms)| (stage.to_owned(), ms))
        }),
        git_identity_missing: stdout
            .lines()
            .chain(stderr.lines())
            .any(|line| line == "Author identity unknown"),
        panic_position: reported_failed_case
            .as_deref()
            .and_then(|case| libtest::panic_position(stdout, case)),
        workspace_profile_failure: reported_failed_case
            .as_deref()
            .filter(|case| {
                phases.libtest_finished_ms.is_some()
                    && libtest::panic_position(stdout, case).is_some()
            })
            .and_then(|case| workspace_profile_failure(stdout, case)),
        cleanup_phase: None,
        case_step: case_steps::observe(stdout, stderr, reported_failed_case.as_deref()),
        activation_io_failure: reported_failed_case
            .as_deref()
            .and_then(|case| libtest::activation_io_failure(stdout, case)),
        reported_failed_case,
    }
}

#[cfg(target_os = "linux")]
pub(crate) fn diagnostic_failed_case(observation: &FailedTestObservation) -> Option<&str> {
    let name = observation.reported_failed_case.as_deref()?;
    (observation.libtest_finished_ms.is_some()
        && observation.cleanup_phase.is_none()
        && valid_failed_case(name)
        && valid_failed_observation_details(observation))
    .then_some(name)
}

#[cfg(any(target_os = "linux", test))]
pub(super) fn valid_failed_observation_details(observation: &FailedTestObservation) -> bool {
    if observation.panic_position.is_some_and(|position| {
        observation.reported_failed_case.is_none() || !libtest::valid_panic_position(position)
    }) {
        return false;
    }
    if !observation
        .case_step
        .as_ref()
        .is_none_or(|trace| trace.valid(observation.reported_failed_case.as_deref()))
    {
        return false;
    }
    if observation
        .activation_io_failure
        .as_ref()
        .is_some_and(|failure| {
            !observation
                .reported_failed_case
                .as_deref()
                .is_some_and(|case| failure.valid(case))
        })
    {
        return false;
    }
    observation
        .fork_join_stage
        .as_ref()
        .is_none_or(|(stage, ms)| *ms <= 90000 && libtest::valid_fork_join_stage(stage))
}

#[cfg(any(target_os = "linux", test))]
pub(super) fn valid_failed_case(name: &str) -> bool {
    libtest::valid_case_name(name)
}

fn reported_millis(text: &str) -> Option<u64> {
    let seconds = text.strip_suffix('s')?;
    let (minutes, seconds) = seconds.split_once("m ").unwrap_or(("0", seconds));
    let (whole, fraction) = seconds.split_once('.').unwrap_or((seconds, "0"));
    if whole.is_empty()
        || fraction.is_empty()
        || fraction.len() > 3
        || ![minutes, whole, fraction]
            .iter()
            .all(|part| part.bytes().all(|b| b.is_ascii_digit()))
    {
        return None;
    }
    let fractional = fraction.parse::<u64>().ok()? * 10_u64.pow(3 - fraction.len() as u32);
    minutes
        .parse::<u64>()
        .ok()?
        .checked_mul(60_000)?
        .checked_add(whole.parse::<u64>().ok()?.checked_mul(1000)?)?
        .checked_add(fractional)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_phase_diagnostics_cover_every_registered_group_without_changing_ordinary_contract() {
        let dir = tempfile::tempdir().unwrap();
        for id in [
            "cockpit-cli/test/interface_reference_generator",
            "cockpit-cli/test/lifecycle",
        ] {
            let (stdout, stderr) = cockpit_verification::task_output_capture_paths(dir.path(), id);
            std::fs::write(stdout, "running 1 test\ntest sample ... ok\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 6.30s\n").unwrap();
            std::fs::write(stderr, "Blocking waiting for file lock on build directory\n    Finished `test` profile [unoptimized] target(s) in 5.20s\n     Running test executable\nCOCKPIT_OBSERVER_LOCK:begin\nCOCKPIT_OBSERVER_LOCK:acquired:3\n").unwrap();
            assert!(diagnose_cargo_phases(id, dir.path(), false).is_none());
            let phases = diagnose_cargo_phases(id, dir.path(), true).unwrap();
            assert_eq!(phases.cargo_finished_ms, Some(5200));
            assert_eq!(phases.libtest_finished_ms, Some(6300));
            assert_eq!(phases.build_lock_message_count, 1);
            assert_eq!(
                phases.process_observer_lock,
                Some(ProcessObserverLock::Acquired { wait_ms: 3 })
            );
        }
        assert!(diagnose_cargo_phases("fixture/test/missing", dir.path(), true).is_none());
    }

    #[test]
    fn distinguishes_actual_observer_lock_wait_from_unmeasured_and_invalid_data() {
        use super::ProcessObserverLock::{Acquired, Failed, Waiting};
        let measure = super::measure_observer_lock;
        let begin = "COCKPIT_OBSERVER_LOCK:begin";
        assert_eq!(
            measure("Blocking waiting for file lock on build directory"),
            None
        );
        assert_eq!(measure(begin), Some(Waiting));
        assert_eq!(
            measure(&format!("{begin}\nCOCKPIT_OBSERVER_LOCK:acquired:46")),
            Some(Acquired { wait_ms: 46 })
        );
        assert_eq!(
            measure(&format!("{begin}\nCOCKPIT_OBSERVER_LOCK:failed:2")),
            Some(Failed { wait_ms: 2 })
        );
        assert_eq!(
            measure(&format!("{begin}\nCOCKPIT_OBSERVER_LOCK:acquired:900000")),
            Some(Acquired { wait_ms: 900_000 })
        );
        for invalid in [
            format!("{begin}\nCOCKPIT_OBSERVER_LOCK:acquired:900001"),
            format!("{begin}\nCOCKPIT_OBSERVER_LOCK:acquired:/private"),
            format!("{begin}\n{begin}"),
            "COCKPIT_OBSERVER_LOCK:acquired:0".to_owned(),
        ] {
            assert_eq!(measure(&invalid), None, "{invalid}");
        }
    }

    #[test]
    fn reported_finalization_operation_requires_exact_unfinished_test() {
        let stdout = format!(
            "running 1 test\ntest {} ... ",
            super::libtest::FINALIZATION_TEST
        );
        let stderr = concat!(
            "Finished `test` profile in 1.60s\nRunning exact test\n",
            "COCKPIT_FINALIZATION:DELETED:mcp_outcomes:begin\n"
        );
        let observed = super::parse_cargo_phases(&stdout, stderr)
            .reported_finalization_work
            .unwrap();
        assert_eq!(observed.case, "DELETED");
        assert_eq!(observed.operation, "mcp_outcomes");
        assert!(
            super::parse_cargo_phases("running 1 test\ntest unrelated ... ", stderr)
                .reported_finalization_work
                .is_none()
        );
        assert!(
            super::parse_cargo_phases(
                &format!("{stdout}ok\ntest result: ok. finished in 1.0s"),
                stderr
            )
            .reported_finalization_work
            .is_none()
        );
    }

    #[test]
    fn cargo_phase_diagnostic_does_not_convert_ambiguous_output_into_timing() {
        let cargo = "\x1b[32m    Finished\x1b[0m `test` profile [unoptimized] target(s) in 1m 02.34s\nRunning tests/a.rs (target/a)\nBlocking waiting for file lock on build directory";
        let tests = "test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 23.45s";
        let parsed = parse_cargo_phases(tests, cargo);
        assert_eq!(parsed.cargo_finished_ms, Some(62_340));
        assert_eq!(parsed.libtest_finished_ms, Some(23_450));
        assert_eq!(parsed.build_lock_message_count, 1);
        let waiting = parse_cargo_phases("\nrunning 1 test\ntest one::case ... ", cargo);
        assert_eq!(
            waiting.reported_unfinished_test.as_deref(),
            Some("one::case")
        );
        assert_eq!(waiting.libtest_finished_ms, None);
        let ambiguous =
            parse_cargo_phases(&format!("{tests}\n{tests}"), &format!("{cargo}\n{cargo}"));
        assert_eq!(ambiguous.cargo_finished_ms, None);
        assert_eq!(ambiguous.libtest_finished_ms, None);
        assert_eq!(reported_millis("18446744073709551615m 1s"), None);
    }

    #[test]
    #[ignore = "real failed diagnostic child A"]
    fn diagnostic_child_a() {
        panic!("raw assertion fixture A must not be exported");
    }

    #[test]
    #[ignore = "real failed diagnostic child B"]
    fn diagnostic_child_b() {
        panic!("raw assertion fixture B must not be exported");
    }

    #[test]
    fn cleanup_phase_retains_known_boundary_and_redacts_unknown_text() {
        let record: cockpit_verification::VerificationExecutionRecord =
            serde_json::from_value(serde_json::json!({
                "nodeId": "cockpit-git/test/source_patch_identity",
                "commandDigest": "fixture",
                "spawned": true,
                "passed": false,
                "exitCode": null,
                "stdout": "",
                "stderr": "",
                "stdoutTruncated": false,
                "stderrTruncated": false,
                "timedOut": false,
                "elapsedMs": 3166,
                "cleanupUncertainty": {
                    "phase": "read_proc_stat",
                    "reason": "synthetic /private/runner/path",
                    "remainingPids": [314],
                    "remainingPidsTruncated": false
                }
            }))
            .unwrap();
        let directory = tempfile::tempdir().unwrap();
        let unselected = super::super::workspace_failure_observation(
            Some(&record),
            false,
            true,
            directory.path(),
        )
        .expect("unselected cleanup failure must retain its supervisor observation");
        assert_eq!(
            serde_json::to_value(&unselected).unwrap()["cleanupPhase"],
            "read_proc_stat"
        );
        let diagnostic = super::super::workspace_cleanup_diagnostic(&record);
        let details: serde_json::Value = serde_json::from_str(
            diagnostic
                .strip_prefix("Cargo test process cleanup is uncertain: ")
                .unwrap(),
        )
        .unwrap();
        assert_eq!(details["phases"], serde_json::json!(["read_proc_stat"]));
        assert_eq!(details["remainingPids"], serde_json::json!([314]));
        assert_eq!(details["elapsedMs"], 3166);
        assert_eq!(details["reasons"][0]["code"], "other");
        assert!(!diagnostic.contains("/private/runner/path"));
        assert!(details["processExitCode"].is_null());
        assert!(details["captureComplete"].is_null());
        let mut compound = record.clone();
        let uncertainty = compound.cleanup_uncertainty.as_mut().unwrap();
        uncertainty.phase = "scan_proc;wait_children;fallback_direct_child_reap_unconfirmed".into();
        uncertainty.reason = "verification cleanup /proc entry budget exceeded;wait for owned verification child: Permission denied (os error 13)".into();
        uncertainty.remaining_pids_truncated = true;
        let details = cleanup_diagnostic(uncertainty, &record);
        assert_eq!(
            details["phases"],
            serde_json::json!([
                "scan_proc",
                "wait_children",
                "fallback_direct_child_reap_unconfirmed"
            ])
        );
        assert_eq!(
            details["reasons"],
            serde_json::json!([
                {"code":"proc_entry_budget","osError":null},
                {"code":"child_wait_failed","osError":13}
            ])
        );
        assert_eq!(details["remainingPidsTruncated"], true);
        uncertainty.phase = "supervisor_outcome_channel".into();
        uncertainty.reason = "verification supervisor closed before a complete outcome;decode verification supervisor message: /private/raw payload".into();
        let details = cleanup_diagnostic(uncertainty, &record);
        assert_eq!(
            details["reasons"],
            serde_json::json!([
                {"code":"closed_before_outcome","osError":null},
                {"code":"message_decode_failed","osError":null}
            ])
        );
        assert!(!details.to_string().contains("/private/raw payload"));

        assert!(
            super::super::workspace_failure_observation(
                Some(&record),
                false,
                false,
                directory.path()
            )
            .is_none()
        );
        for (recorded, expected) in [
            ("supervisor_outcome_channel", "supervisor_outcome_channel"),
            ("read_proc_stat", "read_proc_stat"),
            ("/private/runner/path or raw stderr", "unknown"),
        ] {
            let observation = FailedTestObservation {
                cleanup_phase: Some(ReportedCleanupPhase::from_recorded_phase(recorded)),
                ..FailedTestObservation::default()
            };
            let encoded = serde_json::to_value(&observation).unwrap();
            assert_eq!(encoded["cleanupPhase"], expected);
            assert_eq!(
                serde_json::from_value::<FailedTestObservation>(encoded).unwrap(),
                observation
            );
        }
    }

    #[test]
    fn activation_io_observation_preserves_only_bound_step_and_errno() {
        let case = "adapter_and_governance_boundaries::native_activation_keeps_post_checkpoint_amendment_reviewable";
        let marker = "COCKPIT_ACTIVATION_IO:checkpoint:7:checkpoint:26";
        let capture = |case: &str, marker: &str| {
            format!(
                "\nrunning 1 test\ntest {case} ... FAILED\n\nfailures:\n\n---- {case} stdout ----\nprivate/path\n{marker}\n\nfailures:\n    {case}\n\ntest result: FAILED. 0 passed; 1 failed; 0 ignored; finished in 0.01s\n"
            )
        };
        let stderr = "Finished `test` profile [unoptimized] target(s) in 1.20s\nRunning tests/fixture.rs (target/fixture)";
        let observed = failure_observation(&capture(case, marker), stderr);
        assert!(valid_failed_observation_details(&observed));
        let value = serde_json::to_value(&observed).unwrap();
        assert_eq!(
            value["activationIoFailure"],
            serde_json::json!({"phase":"checkpoint","sequence":7,"operation":"checkpoint","errno":26})
        );
        assert!(!value.to_string().contains("private/path"));
        for invalid in [
            marker.replace(":7:", ":0:"),
            marker.replace(":7:", ":8:"),
            marker.replace(":26", ":4096"),
            marker.replace(":26", ":-1"),
            marker.replace(":26", ":26:private/path"),
            format!("{marker}\n{marker}"),
            marker.replace(":checkpoint:7:", ":missing_commit:7:"),
        ] {
            assert!(
                failure_observation(&capture(case, &invalid), stderr)
                    .activation_io_failure
                    .is_none()
            );
        }
        assert!(
            failure_observation(&capture("unrelated::fixture", marker), stderr)
                .activation_io_failure
                .is_none()
        );
        let mut forged = value;
        forged["activationIoFailure"]["sequence"] = serde_json::json!(8);
        assert!(!valid_failed_observation_details(
            &serde_json::from_value(forged).unwrap()
        ));
    }

    #[test]
    fn generic_failure_observation_names_two_real_libtest_failures_without_panic_text() {
        let executable = std::env::current_exe().unwrap();
        for case in ["diagnostic_child_a", "diagnostic_child_b"] {
            let exact = format!("workspace_package_runner::progress::tests::{case}");
            let output = std::process::Command::new(&executable)
                .args(["--exact", &exact, "--ignored"])
                .output()
                .unwrap();
            assert_eq!(output.status.code(), Some(101));
            let stdout = std::str::from_utf8(&output.stdout).unwrap();
            let stderr = "Finished `test` profile [unoptimized] target(s) in 1.20s\nRunning tests/fixture.rs (target/fixture)";
            let observation = failure_observation(stdout, stderr);
            assert_eq!(
                observation.reported_failed_case.as_deref(),
                Some(exact.as_str())
            );
            let serialized = serde_json::to_string(&observation).unwrap();
            assert!(!serialized.contains("raw assertion fixture"));
        }
    }

    #[test]
    fn manifest_failure_progress_reports_bounded_test_phases_without_raw_capture() {
        let temp = tempfile::tempdir().unwrap();
        let target = "cockpit-cli/test/repository_manifest_source_facts";
        let (stdout, stderr) = cockpit_verification::task_output_capture_paths(temp.path(), target);
        std::fs::create_dir_all(stdout.parent().unwrap()).unwrap();
        std::fs::write(stdout, "test result: FAILED. 1 passed; 1 failed; 0 ignored; finished in 3.10s\nprivate fixture text").unwrap();
        std::fs::write(stderr, "Finished `test` profile [unoptimized] target(s) in 2.10s\nRunning tests/unit.rs (target/unit)").unwrap();
        let diagnostic = diagnose_cargo_phases(target, temp.path(), false).unwrap();
        assert_eq!(diagnostic.cargo_finished_ms, Some(2100));
        assert_eq!(diagnostic.libtest_finished_ms, Some(3100));
        assert!(
            !serde_json::to_string(&diagnostic)
                .unwrap()
                .contains("private")
        );
    }

    #[cfg(unix)]
    #[test]
    fn owned_workspace_progress_handoff_is_bounded_and_never_promotes_partial_coverage() {
        let owner = tempfile::tempdir().unwrap();
        let reporter = tempfile::tempdir().unwrap();
        let source = owner.path().canonicalize().unwrap();
        let destination = reporter.path().canonicalize().unwrap();
        let revision = "1".repeat(40);
        let group = "cockpit-cli/test/fixture";
        let progress = Progress::new(&source, revision.clone(), [group.to_owned()]);
        assert!(!publish_owned_snapshot(&source, &destination, &revision).unwrap());
        progress.record(&mut progress.groups.lock().unwrap(), group, true, 123);
        assert!(publish_owned_snapshot(&source, &destination, &revision).unwrap());
        let bytes = std::fs::read(destination.join(PATH)).unwrap();
        let report: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(report["complete"], false);
        assert_eq!(report["groups"][group]["phase"], "running");
        assert_eq!(report["groups"][group]["startedAtMs"], 123);
        assert!(!destination.join(COVERAGE_PATH).exists());
        assert!(publish_owned_snapshot(&source, &destination, &"2".repeat(40)).is_err());
        for (key, replacement) in [
            ("complete", serde_json::json!(true)),
            ("coverageClaimed", serde_json::json!(true)),
            (
                "groups",
                serde_json::json!({"invalid group": report["groups"][group]}),
            ),
        ] {
            let mut altered = report.clone();
            altered[key] = replacement;
            std::fs::write(source.join(PATH), altered.to_string()).unwrap();
            assert!(publish_owned_snapshot(&source, &destination, &revision).is_err());
        }
        std::fs::write(source.join(PATH), vec![b'x'; 256 * 1024 + 1]).unwrap();
        assert!(publish_owned_snapshot(&source, &destination, &revision).is_err());
        std::fs::remove_file(source.join(PATH)).unwrap();
        std::os::unix::fs::symlink(destination.join(PATH), source.join(PATH)).unwrap();
        assert!(publish_owned_snapshot(&source, &destination, &revision).is_err());
        assert_eq!(std::fs::read(destination.join(PATH)).unwrap(), bytes);
    }

    #[test]
    fn interrupted_group_remains_visible_without_a_coverage_claim() {
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path().canonicalize().unwrap();
        let progress = Progress::new(
            &root,
            "1".repeat(40),
            ["one".into(), "two".into(), "three".into()],
        );
        {
            let mut groups = progress.groups.lock().unwrap();
            progress.record(&mut groups, "one", true, 992_000);
            progress.record(&mut groups, "three", false, 992_001);
            progress.record(&mut groups, "one", true, 992_002);
            progress.record(&mut groups, "one", false, 991_999);
            progress.record(&mut groups, "one", false, 1_378_571);
            progress.record(&mut groups, "two", true, 1_378_575);
            progress.record(&mut groups, "one", true, 1_378_576);
            progress.record(&mut groups, "not-in-plan", true, 1_378_577);
        }
        drop(progress);
        let record: serde_json::Value =
            serde_json::from_slice(&std::fs::read(root.join(PATH)).unwrap()).unwrap();
        assert_eq!(record["kind"], "workspace_package_progress_diagnostic");
        assert_eq!(record["schemaVersion"], 2);
        assert_eq!(record["complete"], false);
        assert_eq!(record["testedRevision"], "1".repeat(40));
        assert_eq!(record["sampledAtMs"], 1_378_575);
        assert_eq!(record["groups"]["one"]["startedAtMs"], 992_000);
        assert_eq!(record["groups"]["one"]["stoppedAtMs"], 1_378_571);
        assert_eq!(record["groups"]["one"]["durationMs"], 386_571);
        assert_eq!(record["groups"]["two"]["startedAtMs"], 1_378_575);
        assert!(record["groups"]["two"]["stoppedAtMs"].is_null());
        assert!(record["groups"]["two"]["durationMs"].is_null());
        assert!(record["groups"]["three"]["startedAtMs"].is_null());
        assert_eq!(record["groups"]["one"]["phase"], "stopped");
        assert_eq!(record["groups"]["two"]["phase"], "running");
        assert_eq!(record["groups"]["three"]["phase"], "not_started");
        assert!(record["groups"].get("not-in-plan").is_none());
        assert!(!root.join(COVERAGE_PATH).exists());
    }
}

#[cfg(all(target_os = "linux", test))]
#[test]
fn diagnostic_progress_distinguishes_running_stopped_and_unstarted_without_coverage() {
    let mut value = serde_json::json!({
        "schemaVersion":2,"kind":"workspace_package_progress_diagnostic","testedRevision":"revision",
        "complete":false,"sampledAtMs":30,"groups":{
            "cockpit-cli/test/active":{"phase":"running","startedAtMs":20,"stoppedAtMs":null,"durationMs":null},
            "cockpit-cli/test/stopped":{"phase":"stopped","startedAtMs":10,"stoppedAtMs":25,"durationMs":15},
            "cockpit-cli/test/waiting":{"phase":"not_started","startedAtMs":null,"stoppedAtMs":null,"durationMs":null}
        }
    });
    let read = |value: &serde_json::Value, expected| {
        let snapshot = serde_json::from_value(value.clone()).unwrap();
        diagnostic_counts(&snapshot, expected)
    };
    let observed = read(&value, "revision").unwrap();
    assert_eq!(observed["running"], 1);
    assert_eq!(observed["notStarted"], 1);
    assert_eq!(observed["stopped"], 1);
    assert_eq!(observed["complete"], false);
    assert!(read(&value, "other").is_none());
    value["groups"]["cockpit-cli/test/stopped"]["durationMs"] = 2.into();
    assert!(read(&value, "revision").is_none());
}

#[cfg(all(target_os = "linux", test))]
#[test]
fn diagnostic_snapshot_reads_real_atomic_writer_and_classifies_rejections() {
    let scratch = tempfile::tempdir().unwrap();
    let path = scratch.path().join(DIAGNOSTIC_PROGRESS);
    let revision = "a".repeat(40);
    assert_eq!(
        diagnostic_snapshot(&path, &revision),
        Err("snapshot_absent")
    );
    let mut progress = Progress::new(
        scratch.path(),
        revision.clone(),
        (0..358).map(|i| format!("fixture/test/case_{i}")),
    );
    progress.private_destination = Some(path.clone());
    assert!(progress.write(&progress.groups.lock().unwrap(), 0));
    let sample = diagnostic_snapshot(&path, &revision).unwrap();
    assert_eq!(sample["notStarted"], 358);
    assert_eq!(sample["running"], 0);
    assert_eq!(
        diagnostic_snapshot(&path, &"b".repeat(40)),
        Err("snapshot_binding")
    );
    std::fs::write(&path, b"invalid").unwrap();
    assert_eq!(
        diagnostic_snapshot(&path, &revision),
        Err("snapshot_decode")
    );
    std::fs::write(&path, vec![0; 256 * 1024 + 1]).unwrap();
    assert_eq!(
        diagnostic_snapshot(&path, &revision),
        Err("snapshot_bounds")
    );
}
