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
    elapsed_ms: u128,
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
        progress.write(&groups);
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
                                elapsed_ms: 0,
                            },
                        )
                    })
                    .collect(),
            ),
        }
    }

    pub(super) fn observe(&self, id: &str, running: bool) {
        if let Ok(mut groups) = self.groups.lock()
            && let Some(group) = groups.get_mut(id)
        {
            group.phase = if running {
                GroupPhase::Running
            } else {
                GroupPhase::Stopped
            };
            group.elapsed_ms = self.started.elapsed().as_millis();
            self.write(&groups);
        }
    }

    fn write(&self, groups: &BTreeMap<String, GroupProgress>) {
        let result =
            crate::local_repository_gates::resolve_target_output(&self.repository, Path::new(PATH))
                .and_then(|path| {
                    crate::local_repository_gates::write_json_atomically(
                        &path,
                        &serde_json::json!({
                            "schemaVersion": 1,
                            "kind": "workspace_package_progress_diagnostic",
                            "testedRevision": self.revision,
                            "complete": false,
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
        progress.observe("one", true);
        progress.observe("one", false);
        progress.observe("two", true);
        progress.observe("not-in-plan", true);
        drop(progress);
        let record: serde_json::Value =
            serde_json::from_slice(&std::fs::read(root.join(PATH)).unwrap()).unwrap();
        assert_eq!(record["kind"], "workspace_package_progress_diagnostic");
        assert_eq!(record["complete"], false);
        assert_eq!(record["groups"]["one"]["phase"], "stopped");
        assert_eq!(record["groups"]["two"]["phase"], "running");
        assert_eq!(record["groups"]["three"]["phase"], "not_started");
        assert!(record["groups"].get("not-in-plan").is_none());
        assert!(!root.join(COVERAGE_PATH).exists());
    }
}
