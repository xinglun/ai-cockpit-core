use super::{COVERAGE_PATH, WORKSPACE_PACKAGE_GATE_ID};
#[cfg(any(target_os = "linux", test))]
pub(super) mod composition_capture;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    io::Read,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Instant,
};

pub(super) mod fixture_assertion;
mod libtest;

const PATH: &str = "target/repository-gate-diagnostics/workspace-package-progress.log";
const OBSERVER_TIMING_GROUP: &str = "cockpit-cli/test/collaboration_scenario_matrix";
const OBSERVER_TIMING_LIMIT_MS: u64 = 900_000;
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
    revision: String,
    started: Instant,
    groups: Mutex<BTreeMap<String, GroupProgress>>,
}

impl Progress {
    pub(super) fn for_hosted(
        repository: &Path,
        report: &Path,
        groups: impl IntoIterator<Item = String>,
    ) -> Option<Arc<Self>> {
        let stage = std::env::var("AI_COCKPIT_GATE_STAGE").ok()?;
        if !cfg!(target_os = "linux")
            || std::env::var("GITHUB_ACTIONS").as_deref() != Ok("true")
            || std::env::var("AI_COCKPIT_GATE_ID").as_deref() != Ok(WORKSPACE_PACKAGE_GATE_ID)
            || !cockpit_verification::incremental_impact::supports_hosted_impact_stage(&stage)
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
                group.reported_cargo_phases = diagnose_cargo_phases(id, capture_directory);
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
        self.write(groups, sampled_at_ms);
    }

    fn write(&self, groups: &BTreeMap<String, GroupProgress>, sampled_at_ms: u128) {
        let result =
            crate::local_repository_gates::resolve_target_output(&self.repository, Path::new(PATH))
                .and_then(|path| {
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
                *wait_ms <= OBSERVER_TIMING_LIMIT_MS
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

fn diagnose_cargo_phases(id: &str, root: &Path) -> Option<ReportedCargoPhases> {
    if !matches!(
        id,
        "cockpit-cli/test/collaboration_scenario_matrix"
            | "cockpit-cli/test/contract_amendment_processes"
            | "cockpit-cli/test/contract_amendment_retained_processes"
            | "cockpit-cli/test/repository_prechecks_regression"
            | "cockpit-cli/test/repository_manifest_source_facts"
    ) {
        return None;
    }
    let (stdout, stderr) = cockpit_verification::task_output_capture_paths(root, id);
    let stdout = read_diagnostic_stream(&stdout)?;
    let stderr = read_diagnostic_stream(&stderr)?;
    let mut phases = parse_cargo_phases(&stdout, &stderr);
    if id == OBSERVER_TIMING_GROUP {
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

pub(super) const AI_COCKPIT_BIN: &str = "cockpit-cli/bin/ai-cockpit";

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum CaptureMarkerShape {
    Absent,
    OneValid,
    OneInvalid,
    OneUnverified,
    Multiple,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct BinCaptureMarkers {
    cargo_finished: CaptureMarkerShape,
    running: CaptureMarkerShape,
    libtest_footer: CaptureMarkerShape,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    observer: Option<BinObserverBoundary>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    harness_wait: Option<BinHarnessWait>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    first_unavailable: Option<BinUnknownBoundary>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct BinHarnessWait {
    elapsed_ms: u32,
    direct_exit_code: Option<u8>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum BinUnknownBoundary {
    ExactTestCase,
    AfterDirectHarness,
    DirectHarnessExit,
}

#[cfg(any(target_os = "linux", test))]
impl BinHarnessWait {
    fn matches(self, boundary: BinObserverBoundary) -> bool {
        use BinObserverBoundary::*;
        match (boundary, self.direct_exit_code) {
            (ReturnedSuccess, Some(0)) => true,
            (ReturnedNonzero, Some(n)) => n != 0,
            (ReturnedWithoutCode | StatusIoUnknown, None) => true,
            _ => false,
        }
    }
}

#[cfg(any(target_os = "linux", test))]
impl BinCaptureMarkers {
    pub(super) fn valid(self) -> bool {
        use CaptureMarkerShape::*;
        matches!(self.running, Absent | OneUnverified | Multiple)
            && self.cargo_finished != OneUnverified
            && self.libtest_footer != OneUnverified
            && self
                .harness_wait
                .is_none_or(|wait| self.observer.is_some_and(|s| wait.matches(s)))
            && match self.first_unavailable {
                None => true,
                Some(BinUnknownBoundary::ExactTestCase) => {
                    self.harness_wait.is_some()
                        && self.observer == Some(BinObserverBoundary::ReturnedNonzero)
                }
                Some(BinUnknownBoundary::AfterDirectHarness) => {
                    self.harness_wait.is_some()
                        && self.observer == Some(BinObserverBoundary::ReturnedSuccess)
                }
                Some(BinUnknownBoundary::DirectHarnessExit) => {
                    self.observer == Some(BinObserverBoundary::ReturnUnobserved)
                }
            }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum BinObserverBoundary {
    Missing,
    Withheld,
    ReturnUnobserved,
    ReturnedSuccess,
    ReturnedNonzero,
    ReturnedWithoutCode,
    StatusIoUnknown,
}

#[cfg(any(target_os = "linux", test))]
fn bin_observer_boundary(
    stdout: &str,
    stderr: &str,
    invocation: &str,
) -> (BinObserverBoundary, Option<BinHarnessWait>) {
    use crate::process_observer_test_runner::{BIN_OBSERVER_PREFIX, valid_bin_invocation};
    use BinObserverBoundary::*;
    if !valid_bin_invocation(invocation)
        || stdout
            .lines()
            .any(|row| row.starts_with(BIN_OBSERVER_PREFIX))
    {
        return (Withheld, None);
    }
    let mut lines = stderr
        .split_inclusive('\n')
        .filter_map(|row| row.strip_prefix(BIN_OBSERVER_PREFIX));
    let Some(start) = lines.next() else {
        return (Missing, None);
    };
    if bin_observer_event(start, invocation) != Some("enter") {
        return (Withheld, None);
    }
    match (lines.next(), lines.next()) {
        (None, None) => (ReturnUnobserved, None),
        (Some(row), None) => bin_observer_event(row, invocation)
            .and_then(bin_observer_return)
            .unwrap_or((Withheld, None)),
        _ => (Withheld, None),
    }
}

#[cfg(any(target_os = "linux", test))]
fn bin_observer_return(row: &str) -> Option<(BinObserverBoundary, Option<BinHarnessWait>)> {
    use BinObserverBoundary::*;
    let (state, detail) = row
        .split_once(':')
        .map_or((row, None), |(a, b)| (a, Some(b)));
    let boundary = match state {
        "success" => ReturnedSuccess,
        "nonzero" => ReturnedNonzero,
        "without_code" => ReturnedWithoutCode,
        "status_io" => StatusIoUnknown,
        _ => return None,
    };
    let Some(detail) = detail else {
        return Some((boundary, None));
    };
    let (duration, code) = detail.split_once(':')?;
    let elapsed_ms = duration.parse::<u32>().ok()?;
    if elapsed_ms.to_string() != duration {
        return None;
    }
    let direct_exit_code = if code == "-" {
        None
    } else {
        let code_number = code.parse::<u8>().ok()?;
        if code_number.to_string() != code {
            return None;
        }
        Some(code_number)
    };
    let wait = BinHarnessWait {
        elapsed_ms,
        direct_exit_code,
    };
    wait.matches(boundary).then_some((boundary, Some(wait)))
}

#[cfg(any(target_os = "linux", test))]
fn bin_observer_event<'a>(row: &'a str, invocation: &str) -> Option<&'a str> {
    row.strip_prefix(invocation)?
        .strip_prefix(':')?
        .strip_suffix('\n')
}

fn marker_shape(mut rows: impl Iterator<Item = CaptureMarkerShape>) -> CaptureMarkerShape {
    let first = rows.next().unwrap_or(CaptureMarkerShape::Absent);
    if rows.next().is_some() {
        CaptureMarkerShape::Multiple
    } else {
        first
    }
}

fn duration_marker_shape(ms: Option<u64>) -> CaptureMarkerShape {
    if ms.is_some() {
        CaptureMarkerShape::OneValid
    } else {
        CaptureMarkerShape::OneInvalid
    }
}

fn finished_profile(line: &str) -> bool {
    line.starts_with("Finished `test` profile")
}

fn libtest_footer(line: &str) -> Option<&str> {
    line.strip_prefix("test result: ")
}

fn bin_capture_markers(stdout: &str, stderr: &str) -> BinCaptureMarkers {
    let lines = || {
        stderr
            .lines()
            .map(|row| crate::no_warnings::strip_ansi_csi(row))
    };
    BinCaptureMarkers {
        observer: None,
        harness_wait: None,
        first_unavailable: None,
        cargo_finished: marker_shape(lines().filter_map(|line| {
            finished_profile(line.trim_start()).then(|| {
                duration_marker_shape(
                    line.rsplit_once(" in ")
                        .and_then(|(_, elapsed)| reported_millis(elapsed)),
                )
            })
        })),
        running: marker_shape(lines().filter_map(|line| {
            line.trim_start()
                .starts_with("Running ")
                .then_some(CaptureMarkerShape::OneUnverified)
        })),
        libtest_footer: marker_shape(stdout.lines().filter_map(|line| {
            libtest_footer(line).map(|footer| {
                duration_marker_shape(
                    footer
                        .rsplit_once("; finished in ")
                        .and_then(|(_, elapsed)| reported_millis(elapsed)),
                )
            })
        })),
    }
}

pub(super) fn matches_bin_capture_terminal(
    id: &str,
    reason: Option<super::GroupFailureReason>,
    timed_out: bool,
    exit_code: Option<i32>,
    signal: Option<i32>,
) -> bool {
    id == AI_COCKPIT_BIN
        && reason == Some(super::GroupFailureReason::CommandFailed)
        && !timed_out
        && exit_code == Some(101)
        && signal.is_none()
}

fn parse_cargo_phases(stdout: &str, stderr: &str) -> ReportedCargoPhases {
    use crate::no_warnings::strip_ansi_csi;

    let mut compile = Vec::new();
    let mut running_count = 0;
    let mut build_lock_message_count = 0;
    for raw in stderr.lines() {
        let line = strip_ansi_csi(raw);
        let line = line.trim_start();
        if finished_profile(line)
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
            let line = libtest_footer(line)?;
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

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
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
    pub(crate) cross_wi_refusal:
        Option<cockpit_cli::cross_wi_acceptance::refusal_diagnostic::RefusalDiagnostic>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) dispatch_fixture_phase: Option<libtest::dispatch_assertion::DispatchFixturePhase>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) fixture_failure_stage: Option<fixture_assertion::Stage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) fixture_detail: Option<fixture_assertion::FixtureDetail>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) dispatch_failure_roster: Option<fixture_assertion::DispatchFailureRoster>,
}

pub(super) fn failure_observation(stdout: &str, stderr: &str) -> FailedTestObservation {
    let phases = parse_cargo_phases(stdout, stderr);
    let reported_failed_case = phases
        .libtest_finished_ms
        .and_then(|_| libtest::completed_failed_case(stdout))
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
        reported_failed_case,
        cross_wi_refusal: None,
        dispatch_fixture_phase: None,
        fixture_failure_stage: None,
        fixture_detail: None,
        dispatch_failure_roster: None,
    }
}

pub(super) struct CompletedFailureCapture<'a> {
    pub(super) group: &'a str,
    pub(super) reason: Option<super::GroupFailureReason>,
    pub(super) timed_out: bool,
    pub(super) exit_code: Option<i32>,
    pub(super) signal: Option<i32>,
    pub(super) stdout: &'a str,
    pub(super) stderr: &'a str,
}

impl FailedTestObservation {
    #[cfg(any(target_os = "linux", test))]
    pub(super) fn attach_owned_bin_observer(
        &mut self,
        stdout: &str,
        stderr: &str,
        invocation: &str,
    ) {
        if let Some(fixture_assertion::FixtureDetail::BinCaptureMarkers(markers)) =
            &mut self.fixture_detail
        {
            let (boundary, wait) = bin_observer_boundary(stdout, stderr, invocation);
            markers.observer = Some(boundary);
            markers.harness_wait = wait;
            markers.first_unavailable = match boundary {
                BinObserverBoundary::ReturnedNonzero
                    if wait.is_some() && self.reported_failed_case.is_none() =>
                {
                    Some(BinUnknownBoundary::ExactTestCase)
                }
                BinObserverBoundary::ReturnedSuccess if wait.is_some() => {
                    Some(BinUnknownBoundary::AfterDirectHarness)
                }
                BinObserverBoundary::ReturnUnobserved => {
                    Some(BinUnknownBoundary::DirectHarnessExit)
                }
                _ => None,
            };
        }
    }

    pub(super) fn attach_known_failure_details(&mut self, capture: CompletedFailureCapture<'_>) {
        use cockpit_cli::cross_wi_acceptance::refusal_diagnostic::{
            CASE, FixtureFailureStage, GROUP,
        };
        if capture.group == GROUP
            && capture.reason == Some(super::GroupFailureReason::CommandFailed)
            && !capture.timed_out
            && capture.exit_code == Some(101)
            && capture.signal.is_none()
            && self.reported_failed_case.as_deref() == Some(CASE)
            && self.libtest_finished_ms.is_some()
            && !self.git_identity_missing
            && self.fork_join_stage.is_none()
        {
            self.cross_wi_refusal = libtest::cross_wi_refusal(capture.stdout, capture.stderr);
            self.fixture_detail =
                libtest::exact_cross_wi_failure_stage(capture.stdout, capture.stderr)
                    .filter(|stage| {
                        *stage != FixtureFailureStage::RefusalConfirmed
                            || self.cross_wi_refusal.is_some()
                    })
                    .map(fixture_assertion::FixtureDetail::CrossWiFixtureStage);
        }
        #[cfg(any(target_os = "linux", test))]
        if composition_capture::matches_terminal(
            capture.group,
            capture.reason,
            capture.timed_out,
            capture.exit_code,
            capture.signal,
        ) {
            self.fixture_detail = Some(
                fixture_assertion::FixtureDetail::CompositionCaptureBoundary(
                    composition_capture::inspect(capture.stdout, capture.stderr),
                ),
            );
        }
        if matches_bin_capture_terminal(
            capture.group,
            capture.reason,
            capture.timed_out,
            capture.exit_code,
            capture.signal,
        ) {
            self.fixture_detail = Some(fixture_assertion::FixtureDetail::BinCaptureMarkers(
                bin_capture_markers(capture.stdout, capture.stderr),
            ));
        }
        if matches_completed_fixture_terminal(
            capture.timed_out,
            capture.reason,
            capture.exit_code,
            capture.signal,
            self,
        ) && let Some(case) = self.reported_failed_case.as_deref()
        {
            if capture.group == libtest::dispatch_assertion::GROUP {
                self.dispatch_failure_roster = fixture_assertion::inspect_dispatch_roster(
                    capture.stdout,
                    capture.stderr,
                    case,
                );
                if self.dispatch_failure_roster.is_none() {
                    self.fixture_detail = fixture_assertion::dispatch_sibling_single(
                        capture.stdout,
                        capture.stderr,
                        case,
                    );
                }
            }
            match fixture_assertion::inspect_completed_capture(
                capture.stdout,
                capture.stderr,
                capture.group,
                case,
            ) {
                Ok(stage) => {
                    self.fixture_failure_stage = Some(stage);
                    if stage
                        == fixture_assertion::Stage::Collaboration(
                            fixture_assertion::CollaborationStage::Peer,
                        )
                    {
                        self.fixture_detail =
                            fixture_assertion::peer_calls(capture.stdout, capture.stderr);
                    }
                }
                Err(reason)
                    if matches_dispatch_fixture_terminal(
                        capture.group,
                        capture.timed_out,
                        capture.reason,
                        capture.exit_code,
                        capture.signal,
                        self,
                    ) =>
                {
                    self.fixture_detail = Some(
                        fixture_assertion::FixtureDetail::DispatchMarkerRejection(reason),
                    );
                }
                Err(_) => {}
            }
        }
        if self.fixture_failure_stage.is_none()
            && matches_dispatch_fixture_terminal(
                capture.group,
                capture.timed_out,
                capture.reason,
                capture.exit_code,
                capture.signal,
                self,
            )
        {
            self.dispatch_fixture_phase =
                libtest::dispatch_assertion::completed_dispatch_assertion(capture.stdout);
        }
    }
}

pub(super) fn matches_completed_fixture_terminal(
    timed_out: bool,
    reason: Option<super::GroupFailureReason>,
    exit_code: Option<i32>,
    signal: Option<i32>,
    observation: &FailedTestObservation,
) -> bool {
    reason == Some(super::GroupFailureReason::CommandFailed)
        && !timed_out
        && exit_code == Some(101)
        && signal.is_none()
        && observation.libtest_finished_ms.is_some()
        && observation.reported_failed_case.is_some()
}

pub(super) fn matches_dispatch_fixture_terminal(
    group: &str,
    timed_out: bool,
    reason: Option<super::GroupFailureReason>,
    exit_code: Option<i32>,
    signal: Option<i32>,
    observation: &FailedTestObservation,
) -> bool {
    use libtest::dispatch_assertion::{CASE, GROUP};
    group == GROUP
        && reason == Some(super::GroupFailureReason::CommandFailed)
        && !timed_out
        && exit_code == Some(101)
        && signal.is_none()
        && observation.reported_failed_case.as_deref() == Some(CASE)
        && observation.libtest_finished_ms.is_some()
}

#[cfg(any(target_os = "linux", test))]
pub(super) fn matches_dispatch_failure_roster(
    group: &str,
    timed_out: bool,
    reason: super::GroupFailureReason,
    exit_code: Option<i32>,
    signal: Option<i32>,
    observation: &FailedTestObservation,
) -> bool {
    observation.dispatch_failure_roster.is_none_or(|detail| {
        group == libtest::dispatch_assertion::GROUP
            && matches_completed_fixture_terminal(
                timed_out,
                Some(reason),
                exit_code,
                signal,
                observation,
            )
            && observation.fixture_failure_stage.is_none()
            && observation
                .reported_failed_case
                .as_deref()
                .is_some_and(|case| {
                    let direct = case == libtest::dispatch_assertion::CASE;
                    let legacy = &observation.fixture_detail;
                    (if direct {
                        matches!(
                            legacy,
                            Some(fixture_assertion::FixtureDetail::DispatchMarkerRejection(
                                fixture_assertion::MarkerRejection::NonSingleton
                            ))
                        )
                    } else {
                        legacy.is_none() && observation.dispatch_fixture_phase.is_none()
                    }) && detail.matches_case(case)
                })
    })
}

#[cfg(any(target_os = "linux", test))]
pub(super) fn valid_fork_join_observation(observation: &FailedTestObservation) -> bool {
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
        let diagnostic = diagnose_cargo_phases(target, temp.path()).unwrap();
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
