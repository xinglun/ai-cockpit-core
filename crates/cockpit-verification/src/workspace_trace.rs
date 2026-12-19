#[cfg(target_os = "linux")]
pub(crate) mod scheduler_admission;

#[cfg(target_os = "linux")]
pub(crate) mod fixed_worker;

use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs::OpenOptions,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    time::Instant,
};

const CAP: u64 = 2 * 1024 * 1024;
const FRAME_CAP: usize = 650;
const GROUP_CAP: usize = 192;
const UNMATCHED_CAP: usize = 32;
pub const FILE: &str = "workspace-package-boundaries.jsonl";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    WorkspaceOwner,
    Dispatch,
    Admission,
    Spawn,
    Wait,
    Reap,
    RequestWrite,
    StartupResponse,
    OutcomeRead,
    OutcomeValidation,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Enter,
    Ok,
    ChildFailed,
    TimedOut,
    Deadline,
    Rejected,
    SpawnFailed,
    Reaped,
    Retained,
    WaitFailed,
    Unobserved,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceTrace {
    path: PathBuf,
    revision: String,
    started: Instant,
    invocation: String,
    device: u64,
    inode: u64,
    worker_files: [Option<(u64, u64)>; 3],
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Event {
    revision: String,
    invocation: String,
    group: String,
    phase: Phase,
    status: Status,
    elapsed_ms: u64,
}

fn revision_valid(s: &str) -> bool {
    s.len() == 40
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn group_valid(s: &str, phase: Phase) -> bool {
    if phase == Phase::WorkspaceOwner {
        return s == "workspace_package_tests";
    }
    if s.len() > GROUP_CAP {
        return false;
    }
    let mut parts = s.split('/');
    let id = |s: &str| {
        !s.is_empty()
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    };
    matches!((parts.next(), parts.next(), parts.next(), parts.next()),
        (Some(package), Some("lib" | "bin" | "test" | "bench" | "example"), Some(target), None)
            if id(package) && id(target))
}

impl WorkspaceTrace {
    #[cfg(target_os = "linux")]
    pub fn create(scratch: &Path, revision: &str) -> io::Result<Self> {
        use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
        if !revision_valid(revision) || scratch.canonicalize()? != scratch {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "unbound Workspace trace scope",
            ));
        }
        let path = scratch.join(FILE);
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)?;
        let metadata = file.metadata()?;
        Ok(Self {
            invocation: invocation_for(&path, revision),
            path,
            revision: revision.into(),
            started: Instant::now(),
            device: metadata.dev(),
            inode: metadata.ino(),
            worker_files: std::array::from_fn(|slot| {
                let file = OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .mode(0o600)
                    .open(scratch.join(slot_name(slot)))
                    .ok()?;
                let meta = file.metadata().ok()?;
                Some((meta.dev(), meta.ino()))
            }),
        })
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn slot_file(
        &self,
        slot: usize,
        ordinal: u16,
        group: &str,
    ) -> Option<std::fs::File> {
        let binding = self.worker_files.get(slot).copied().flatten()?;
        let path = self.path.with_file_name(slot_name(slot));
        fixed_worker::prepare(&path, binding, ordinal, group, &self.invocation).ok()
    }

    #[cfg(target_os = "linux")]
    pub fn invocation_id(&self) -> &str {
        &self.invocation
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn started(&self) -> Instant {
        self.started
    }

    #[cfg(target_os = "linux")]
    pub fn observe(&self, group: &str, phase: Phase, status: Status) {
        let _ = self.write(group, phase, status);
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn owner_step<T, E>(
        trace: Option<(&Self, &str)>,
        phase: Phase,
        operation: impl FnOnce() -> Result<T, E>,
    ) -> Result<T, E> {
        if let Some((trace, group)) = trace {
            trace.observe(group, phase, Status::Enter);
        }
        let result = operation();
        if let Some((trace, group)) = trace {
            trace.observe(
                group,
                phase,
                if result.is_ok() {
                    Status::Ok
                } else {
                    Status::ChildFailed
                },
            );
        }
        result
    }

    #[cfg(target_os = "linux")]
    fn write(&self, group: &str, phase: Phase, status: Status) -> io::Result<()> {
        use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
        if !group_valid(group, phase) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut file = OpenOptions::new()
            .append(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(&self.path)?;
        let meta = file.metadata()?;
        if !meta.is_file()
            || meta.nlink() != 1
            || meta.len() > CAP - FRAME_CAP as u64
            || meta.dev() != self.device
            || meta.ino() != self.inode
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut bytes = serde_json::to_vec(&Event {
            revision: self.revision.clone(),
            invocation: self.invocation.clone(),
            group: group.into(),
            phase,
            status,
            elapsed_ms: self.started.elapsed().as_millis().min(u64::MAX as u128) as u64,
        })?;
        bytes.push(b'\n');
        if bytes.len() > FRAME_CAP {
            return Err(io::ErrorKind::InvalidData.into());
        }
        if file.write(&bytes)? != bytes.len() {
            return Err(io::ErrorKind::WriteZero.into());
        }
        Ok(())
    }
}

#[cfg(target_os = "linux")]
fn slot_name(slot: usize) -> String {
    format!("workspace-worker-{slot}.trace")
}

fn invocation_for(path: &Path, revision: &str) -> String {
    let mut bytes = revision.as_bytes().to_vec();
    bytes.push(0);
    bytes.extend(path.as_os_str().as_encoded_bytes());
    cockpit_core::Digest::sha256_bytes(&bytes).to_string()
}

#[cfg(target_os = "linux")]
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct OpenDispatch {
    dispatch_at_ms: u64,
    last_at_ms: u64,
    last_phase: Phase,
    last_status: Status,
    target_start_observed: bool,
}

#[cfg(target_os = "linux")]
#[derive(Default)]
struct CutoffProjection {
    open: BTreeMap<String, OpenDispatch>,
    dispatch_entries: usize,
    target_start_entries: usize,
    boundary_tick_omitted: usize,
}

#[cfg(target_os = "linux")]
impl CutoffProjection {
    fn observe(&mut self, cutoff_ms: u64, event: &Event) {
        if event.phase == Phase::WorkspaceOwner || event.elapsed_ms > cutoff_ms {
            return;
        }
        if event.elapsed_ms == cutoff_ms {
            self.boundary_tick_omitted += 1;
            return;
        }
        if event.phase == Phase::Dispatch {
            if event.status == Status::Enter {
                self.dispatch_entries += 1;
                self.open.insert(
                    event.group.clone(),
                    OpenDispatch {
                        dispatch_at_ms: event.elapsed_ms,
                        last_at_ms: event.elapsed_ms,
                        last_phase: event.phase,
                        last_status: event.status,
                        target_start_observed: false,
                    },
                );
            } else {
                self.open.remove(&event.group);
            }
        } else if let Some(row) = self.open.get_mut(&event.group) {
            let target_started = event.phase == Phase::Wait && event.status == Status::Enter;
            self.target_start_entries += usize::from(target_started);
            row.target_start_observed |= target_started;
            row.last_at_ms = event.elapsed_ms;
            row.last_phase = event.phase;
            row.last_status = event.status;
        }
    }
}

#[cfg(target_os = "linux")]
pub fn project(scratch: &Path, revision: &str) -> io::Result<serde_json::Value> {
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
    let path = scratch.join(FILE);
    if !revision_valid(revision) || scratch.canonicalize()? != scratch {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(&path)?;
    let before = file.metadata()?;
    if !before.is_file() || before.nlink() != 1 || before.len() == 0 || before.len() > CAP {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut data = Vec::new();
    (&file).take(CAP + 1).read_to_end(&mut data)?;
    let after = file.metadata()?;
    if data.len() as u64 != before.len()
        || before.modified()? != after.modified()?
        || before.len() != after.len()
    {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let invocation = invocation_for(&path, revision);
    let admission_report = scheduler_admission::read(scratch, revision, &invocation);
    let owner_cutoff_ms = admission_report
        .as_ref()
        .ok()
        .and_then(|report| report.owner_cutoff_ms);
    let mut cutoff_projection = CutoffProjection::default();
    let mut open = BTreeMap::new();
    let mut completed = BTreeMap::new();
    let mut failed_groups = std::collections::BTreeSet::new();
    let lines = data.split_inclusive(|byte| *byte == b'\n');
    let mut incomplete_tail = false;
    for (ordinal, line) in lines.enumerate() {
        if line.len() > FRAME_CAP {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let Some(line) = line.strip_suffix(b"\n") else {
            incomplete_tail = true;
            break;
        };
        let event: Event = serde_json::from_slice(line)?;
        if event.revision != revision
            || event.invocation != invocation
            || !group_valid(&event.group, event.phase)
            || event.elapsed_ms > 4_800_000
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        if let Some(cutoff_ms) = owner_cutoff_ms {
            cutoff_projection.observe(cutoff_ms, &event);
        }
        if event.phase == Phase::Dispatch && !matches!(event.status, Status::Enter | Status::Ok) {
            failed_groups.insert(event.group.clone());
        }
        let key = (event.group.clone(), event.phase);
        if event.status == Status::Enter {
            if open.insert(key, (ordinal, event)).is_some() {
                return Err(io::ErrorKind::InvalidData.into());
            }
        } else {
            let (_, start) = open.remove(&key).ok_or(io::ErrorKind::InvalidData)?;
            let duration_ms = event
                .elapsed_ms
                .checked_sub(start.elapsed_ms)
                .ok_or(io::ErrorKind::InvalidData)?;
            completed.insert(key, serde_json::json!({
                "group": event.group, "phase": event.phase, "result": event.status, "elapsedMs": duration_ms,
            }));
        }
    }
    let mut open = open.into_values().collect::<Vec<_>>();
    open.sort_by_key(|(ordinal, _)| std::cmp::Reverse(*ordinal));
    let total = open.len();
    let observed_pending = open
        .iter()
        .filter(|(_, e)| e.phase == Phase::Dispatch)
        .map(|(_, e)| e.group.clone())
        .collect::<Vec<_>>();
    let unmatched = open
        .into_iter()
        .take(UNMATCHED_CAP)
        .map(|(ordinal, e)| {
            serde_json::json!({
                "group": e.group, "phase": e.phase, "sinceMs": e.elapsed_ms,
                "eventOrdinal": ordinal + 1, "result": "unknown",
            })
        })
        .collect::<Vec<_>>();
    let mut completions = completed.into_values().collect::<Vec<_>>();
    completions.sort_by_key(|row| {
        let owner_error = row["result"] == "child_failed"
            && matches!(
                row["phase"].as_str(),
                Some("request_write" | "startup_response" | "outcome_read" | "outcome_validation")
            );
        (
            !owner_error,
            std::cmp::Reverse(row["elapsedMs"].as_u64().unwrap_or_default()),
        )
    });
    let total_completed = completions.len();
    completions.truncate(UNMATCHED_CAP);
    let deadline_snapshot = match owner_cutoff_ms {
        Some(cutoff_ms) if !incomplete_tail => {
            let rows = cutoff_projection
                .open
                .iter()
                .take(3)
                .map(|(group, row)| serde_json::json!({"group": group, "boundary": row}))
                .collect::<Vec<_>>();
            serde_json::json!({
                "state": "observed_open_dispatch",
                "cutoffMs": cutoff_ms,
                "rows": rows,
                "omitted": cutoff_projection.open.len() - rows.len(),
                "dispatchEntries": cutoff_projection.dispatch_entries,
                "targetStartEntries": cutoff_projection.target_start_entries,
                "boundaryTickOmitted": cutoff_projection.boundary_tick_omitted,
            })
        }
        Some(_) => serde_json::json!({"state": "withheld"}),
        None => serde_json::json!({"state": "unavailable"}),
    };
    let admission = match admission_report {
        Ok(report) => serde_json::json!({"state": "observed_after_join", "report": report}),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            serde_json::json!({"state": "unavailable"})
        }
        Err(_) => serde_json::json!({"state": "withheld"}),
    };
    let selected = cutoff_projection
        .open
        .keys()
        .cloned()
        .chain(observed_pending)
        .chain(failed_groups)
        .fold(Vec::new(), |mut groups, group| {
            if !groups.contains(&group) {
                groups.push(group);
            }
            groups
        });
    let omitted_scopes = selected.len().saturating_sub(3);
    let selected = selected
        .iter()
        .take(3)
        .map(String::as_str)
        .collect::<Vec<_>>();
    let details = (0..3).filter_map(|slot| {
        if selected.is_empty() { return None; }
        let role = "worker";
        let rows = fixed_worker::read_slot(&scratch.join(slot_name(slot)), &invocation, &selected);
        Some(match rows {
            Ok(rows) => serde_json::json!({"role": role, "slot": slot%3, "state":"observed", "groups":
                rows.into_iter().map(|(group, (incomplete, frames))|
                    serde_json::json!({"group":group,"incomplete":incomplete,"sequence":
                        frames.into_iter().map(|f| serde_json::json!([f.op, f.at_ms, f.status])).collect::<Vec<_>>()}))
                        .collect::<Vec<_>>() }),
            Err(_) => serde_json::json!({"role": role, "slot": slot%3, "state":"unavailable"}),
        })
    }).collect::<Vec<_>>();
    Ok(serde_json::json!({
        "details": serde_json::json!({"selected": selected, "omittedScopes": omitted_scopes, "clockRelation": "unknown", "streams": details}),
        "schedulerAdmission": admission,
        "deadlineSnapshot": deadline_snapshot,
        "schemaVersion": 1, "kind": "linux_workspace_boundary_diagnostic", "revision": revision,
        "invocation": invocation, "incompleteTail": incomplete_tail, "unmatched": unmatched,
        "unmatchedTotal": total, "completedTotal": total_completed, "completed": completions,
        "workerOccupancy": "unknown", "formalAcceptance": false,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ProcessStartGate, VerificationCommand, VerificationReusePolicy,
        VerificationSupervisorLaunch,
        execute_bounded_with_process_observer_and_start_gate_supervised,
    };
    use std::{process::Command, sync::Arc, time::Duration};

    const REVISION: &str = "1111111111111111111111111111111111111111";
    const GROUP: &str = "trace-fixture/test/case";

    fn scratch() -> tempfile::TempDir {
        tempfile::tempdir().expect("trace scratch")
    }

    #[test]
    fn owner_step_report_separates_returned_error_and_open_wait() {
        let dir = scratch();
        let canonical = dir.path().canonicalize().unwrap();
        let trace = WorkspaceTrace::create(&canonical, REVISION).unwrap();
        let injected =
            WorkspaceTrace::owner_step(Some((&trace, GROUP)), Phase::RequestWrite, || {
                Err::<(), _>(std::io::ErrorKind::BrokenPipe)
            });
        assert_eq!(injected, Err(std::io::ErrorKind::BrokenPipe));
        trace.observe(GROUP, Phase::StartupResponse, Status::Enter);
        let summary = project(&canonical, REVISION).unwrap();
        assert!(
            summary["completed"]
                .as_array()
                .unwrap()
                .iter()
                .any(|row| row["group"] == GROUP
                    && row["phase"] == "request_write"
                    && row["result"] == "child_failed")
        );
        let unmatched = summary["unmatched"].as_array().unwrap();
        assert_eq!(unmatched.len(), 1);
        assert_eq!(unmatched[0]["phase"], "startup_response");
        assert_eq!(unmatched[0]["result"], "unknown");
    }

    #[test]
    fn still_open_dispatch_is_selected_without_owner_cutoff_sidecar() {
        let dir = scratch();
        let canonical = dir.path().canonicalize().unwrap();
        let trace = WorkspaceTrace::create(&canonical, REVISION).unwrap();
        trace.observe(GROUP, Phase::Dispatch, Status::Enter);
        trace.observe(GROUP, Phase::Spawn, Status::Enter);
        let summary = project(&canonical, REVISION).unwrap();
        assert_eq!(summary["deadlineSnapshot"]["state"], "unavailable");
        assert_eq!(summary["details"]["selected"], serde_json::json!([GROUP]));
        assert_eq!(summary["details"]["clockRelation"], "unknown");
    }

    #[test]
    fn normal_start_failure_and_cutoff_follow_actual_supervised_owner() {
        for (case, expected, success) in [
            ("normal", "reaped", true),
            ("missing", "spawn_failed", false),
            ("deadline", "deadline", false),
        ] {
            let directory = scratch();
            let path = directory.path().canonicalize().expect("trace root");
            let trace = WorkspaceTrace::create(&path, REVISION).expect("trace file");
            let supervisor = if case == "missing" {
                VerificationSupervisorLaunch::new(path.join("not-a-supervisor"), Vec::new())
            } else {
                VerificationSupervisorLaunch::test_harness(
                    std::env::current_exe().expect("supervisor worker"),
                    vec![
                        "--exact".into(),
                        "tests::verifier_supervisor_worker_entry".into(),
                        "--nocapture".into(),
                    ],
                )
            };
            let supervisor = if case == "deadline" {
                supervisor.with_owner_deadline(Instant::now())
            } else {
                supervisor
            }
            .with_workspace_trace(trace);
            let gate: ProcessStartGate = Arc::new(|_, start| start());
            let receipt = execute_bounded_with_process_observer_and_start_gate_supervised(
                vec![VerificationCommand::new(
                    GROUP,
                    "/usr/bin/true",
                    Vec::<String>::new(),
                    VerificationReusePolicy::NeverReuse,
                )],
                1,
                |_, _, _| Ok(()),
                gate,
                supervisor,
            )
            .expect("real scheduler terminal");
            assert_eq!(receipt.execution_records[0].passed, success);
            let summary = project(&path, REVISION).expect("retained projection");
            assert_eq!(summary["unmatchedTotal"], 0);
            assert_eq!(summary["formalAcceptance"], false);
            let rows = summary["completed"].as_array().expect("paired phases");
            assert!(rows.iter().any(|r| r["phase"] == "dispatch"));
            assert!(rows.iter().any(|r| r["result"] == expected));
            assert_eq!(
                rows.iter().any(|r| r["phase"] == "spawn"),
                case != "deadline"
            );
            assert_eq!(rows.iter().any(|r| r["phase"] == "wait"), case == "normal");
        }
    }

    #[test]
    fn scheduler_sidecar_survives_the_regular_deadline_join_without_changing_acceptance() {
        for traced in [false, true] {
            let directory = scratch();
            let path = directory.path().canonicalize().expect("trace root");
            let trace = WorkspaceTrace::create(&path, REVISION).expect("trace file");
            let key = "workspace_package_tests";
            trace.observe(key, Phase::WorkspaceOwner, Status::Enter);
            let limit = Instant::now() + Duration::from_millis(600);
            let supervisor = VerificationSupervisorLaunch::test_harness(
                std::env::current_exe().expect("supervisor worker"),
                vec![
                    "--exact".into(),
                    "tests::verifier_supervisor_worker_entry".into(),
                    "--nocapture".into(),
                ],
            )
            .with_ordered_full_budget_reservations()
            .with_owner_deadline(limit);
            let supervisor = if traced {
                supervisor.with_workspace_trace(trace.clone())
            } else {
                supervisor
            };
            let gate: ProcessStartGate = Arc::new(|_, start| start());
            let observed_start = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let observer_start = observed_start.clone();
            let receipt = execute_bounded_with_process_observer_and_start_gate_supervised(
                vec![
                    VerificationCommand::new(
                        "aa/test/slow",
                        "/usr/bin/sleep",
                        vec!["10".into()],
                        VerificationReusePolicy::NeverReuse,
                    )
                    .with_resource_weight(1),
                    VerificationCommand::new(
                        "bb/test/full",
                        "/usr/bin/true",
                        Vec::new(),
                        VerificationReusePolicy::NeverReuse,
                    )
                    .with_resource_weight(3),
                    VerificationCommand::new(
                        "cc/test/tail",
                        "/usr/bin/true",
                        Vec::new(),
                        VerificationReusePolicy::NeverReuse,
                    )
                    .with_resource_weight(1),
                ],
                3,
                move |id, _, started| {
                    if id == "aa/test/slow" && started {
                        observer_start.store(true, std::sync::atomic::Ordering::Relaxed);
                    }
                    Ok(())
                },
                gate,
                supervisor,
            )
            .expect("regular worker joins");
            assert!(!receipt.passed);
            assert!(
                observed_start.load(std::sync::atomic::Ordering::Relaxed),
                "native cutoff positive control did not observe the slow target start"
            );
            assert!(
                receipt
                    .execution_records
                    .iter()
                    .any(|entry| entry.node_id == "aa/test/slow"
                        && entry.spawned
                        && entry.timed_out)
            );
            assert!(receipt.execution_records.iter().all(|entry| !entry.passed));
            trace.observe(key, Phase::WorkspaceOwner, Status::Deadline);
            let summary = project(&path, REVISION).expect("outer read after regular deadline");
            let admission = &summary["schedulerAdmission"];
            assert_eq!(summary["unmatchedTotal"], 0);
            assert_eq!(summary["formalAcceptance"], false);
            if traced {
                assert_eq!(admission["state"], "observed_after_join");
                let last = &admission["report"]["latestBeforeDeadline"];
                assert_eq!(last["decision"], "ordered_drain");
                assert_eq!(last["group"], "bb/test/full");
                assert_eq!(last["reserved"], 1);
                assert_eq!(last["available"], 2);
                assert_eq!(last["weight"], 3);
                let snapshot = &summary["deadlineSnapshot"];
                assert_eq!(snapshot["state"], "observed_open_dispatch");
                let rows = snapshot["rows"].as_array().expect("cutoff dispatch rows");
                assert_eq!(
                    rows.len(),
                    1,
                    "expected known running slow target at cutoff"
                );
                assert_eq!(rows[0]["group"], "aa/test/slow");
                assert_eq!(rows[0]["boundary"]["targetStartObserved"], true);
                assert_eq!(rows[0]["boundary"]["lastPhase"], "wait");
                assert_eq!(rows[0]["boundary"]["lastStatus"], "enter");
                assert!(
                    rows[0]["boundary"]["lastAtMs"].as_u64().unwrap()
                        < snapshot["cutoffMs"].as_u64().unwrap()
                );
            } else {
                assert_eq!(admission["state"], "unavailable");
            }
        }
    }

    #[test]
    fn latest_unmatched_uses_append_order_when_events_share_a_tick() {
        let directory = scratch();
        let path = directory.path().canonicalize().expect("parent scope");
        let trace = WorkspaceTrace::create(&path, REVISION).expect("trace file");
        let mut writer = OpenOptions::new()
            .append(true)
            .open(&trace.path)
            .expect("synthetic producer");
        for group in ["fixture/test/earlier", "fixture/test/latest"] {
            let event = Event {
                revision: REVISION.into(),
                invocation: trace.invocation.clone(),
                group: group.into(),
                phase: Phase::Wait,
                status: Status::Enter,
                elapsed_ms: 10,
            };
            serde_json::to_writer(&mut writer, &event).expect("synthetic event");
            writer.write_all(b"\n").expect("close synthetic frame");
        }
        drop(writer);
        let summary = project(&path, REVISION).expect("retained projection");
        assert_eq!(summary["unmatchedTotal"], 2);
        assert_eq!(summary["unmatched"][0]["group"], "fixture/test/latest");
        assert_eq!(summary["unmatched"][0]["eventOrdinal"], 2);
    }

    #[test]
    fn workspace_trace_test_open_entry() {
        let Some(path) = std::env::var_os("AI_COCKPIT_TEST_TRACE_BOUNDARY_CHILD") else {
            return;
        };
        let trace = WorkspaceTrace::create(Path::new(&path), REVISION).expect("trace");
        trace.observe(GROUP, Phase::Wait, Status::Enter);
        std::thread::sleep(Duration::from_secs(15));
    }

    #[test]
    fn parent_preserves_last_open_scope_after_child_kill() {
        let directory = scratch();
        let path = directory.path().canonicalize().expect("parent scope");
        let mut child = Command::new(std::env::current_exe().expect("test binary"))
            .args([
                "--exact",
                "workspace_trace::tests::workspace_trace_test_open_entry",
            ])
            .env("AI_COCKPIT_TEST_TRACE_BOUNDARY_CHILD", &path)
            .spawn()
            .expect("start synthetic owner");
        let cutoff = Instant::now() + Duration::from_secs(5);
        let started = loop {
            if project(&path, REVISION)
                .ok()
                .is_some_and(|s| s["unmatchedTotal"] == 1)
            {
                break true;
            }
            if Instant::now() >= cutoff {
                break false;
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        child.kill().expect("stop synthetic owner");
        assert!(!child.wait().expect("reap synthetic owner").success());
        assert!(started);
        let summary = project(&path, REVISION).expect("read after kill");
        let unmatched = &summary["unmatched"][0];
        assert_eq!(unmatched["group"], GROUP);
        assert_eq!(unmatched["phase"], "wait");
        assert_eq!(unmatched["result"], "unknown");
        assert_eq!(summary["workerOccupancy"], "unknown");
        assert_eq!(summary["schedulerAdmission"]["state"], "unavailable");
        assert_eq!(summary["completedTotal"], 0);
        assert!(project(&path, &"2".repeat(40)).is_err());
    }
}
