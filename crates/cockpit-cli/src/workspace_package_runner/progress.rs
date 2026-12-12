use super::{COVERAGE_PATH, WORKSPACE_PACKAGE_GATE_ID};
use serde::Serialize;
use std::{
    collections::BTreeMap,
    io::Read,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Instant,
};

const PATH: &str = "target/repository-gate-diagnostics/workspace-package-progress.log";
const MAX_GROUPS: usize = 512;
const MAX_ID_BYTES: usize = 192;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum GroupPhase {
    NotStarted,
    Running,
    Stopped,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct GroupProgress {
    phase: GroupPhase,
    started_at_ms: Option<u128>,
    stopped_at_ms: Option<u128>,
    duration_ms: Option<u128>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reported_cargo_phases: Option<ReportedCargoPhases>,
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

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ReportedCargoPhases {
    cargo_finished_ms: Option<u64>,
    libtest_finished_ms: Option<u64>,
    build_lock_message_count: usize,
}

fn diagnose_cargo_phases(id: &str, root: &Path) -> Option<ReportedCargoPhases> {
    if !matches!(
        id,
        "cockpit-cli/test/collaboration_scenario_matrix"
            | "cockpit-cli/test/contract_amendment_processes"
            | "cockpit-cli/test/repository_prechecks_regression"
    ) {
        return None;
    }
    let (stdout, stderr) = cockpit_verification::task_output_capture_paths(root, id);
    let stdout = read_diagnostic_stream(&stdout)?;
    let stderr = read_diagnostic_stream(&stderr)?;
    Some(parse_cargo_phases(&stdout, &stderr))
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
    ReportedCargoPhases {
        cargo_finished_ms: if compile.len() == 1 { compile[0] } else { None },
        libtest_finished_ms: if running_count == 1 && libtest.len() == 1 {
            libtest[0]
        } else {
            None
        },
        build_lock_message_count,
    }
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
    fn cargo_phase_diagnostic_does_not_convert_ambiguous_output_into_timing() {
        let cargo = "\x1b[32m    Finished\x1b[0m `test` profile [unoptimized] target(s) in 1m 02.34s\nRunning tests/a.rs (target/a)\nBlocking waiting for file lock on build directory";
        let tests = "test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 23.45s";
        let parsed = parse_cargo_phases(tests, cargo);
        assert_eq!(parsed.cargo_finished_ms, Some(62_340));
        assert_eq!(parsed.libtest_finished_ms, Some(23_450));
        assert_eq!(parsed.build_lock_message_count, 1);
        let ambiguous =
            parse_cargo_phases(&format!("{tests}\n{tests}"), &format!("{cargo}\n{cargo}"));
        assert_eq!(ambiguous.cargo_finished_ms, None);
        assert_eq!(ambiguous.libtest_finished_ms, None);
        assert_eq!(reported_millis("18446744073709551615m 1s"), None);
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
