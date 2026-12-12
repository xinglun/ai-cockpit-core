use super::{COVERAGE_PATH, WORKSPACE_PACKAGE_GATE_ID};
use serde::Serialize;
use std::{
    collections::BTreeMap,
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
        if !matches!(revision.len(), 40 | 64)
            || !revision.bytes().all(|byte| byte.is_ascii_hexdigit())
        {
            return None;
        }
        let progress = Self::new(repository, revision, groups);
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
                            },
                        )
                    })
                    .collect(),
            ),
        }
    }

    pub(super) fn observe(&self, id: &str, running: bool) {
        if let Ok(mut groups) = self.groups.lock() {
            self.record(&mut groups, id, running, self.started.elapsed().as_millis());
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

#[cfg(test)]
mod tests {
    use super::*;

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
