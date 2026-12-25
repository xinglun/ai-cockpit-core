use super::prepared_idle_rule::{
    prepared_checkpoint_idle_transition, prepared_retry_status_holds,
    unchanged_checkpoint_failure_limit,
};
use super::*;
use crate::LifecycleLockGuard;

const RECORD_LIMIT: u64 = 4096;

#[derive(Clone, Copy)]
pub(in crate::lifecycle) enum PreparedRetryStep {
    Preflight,
    Checkpoint,
}

impl PreparedRetryStep {
    fn code(self) -> &'static str {
        match self {
            Self::Preflight => "prepared_start_preflight",
            Self::Checkpoint => "prepared_start_checkpoint",
        }
    }

    fn reason(self) -> &'static str {
        match self {
            Self::Preflight => "prepared_start_preflight_blocked",
            Self::Checkpoint => "checkpoint_verification_already_recorded",
        }
    }

    fn record_name(self, work_item_id: &str) -> String {
        let phase = match self {
            Self::Preflight => "preflight",
            Self::Checkpoint => "checkpoint",
        };
        format!("{work_item_id}.prepared-{phase}-idle.json")
    }

    pub(in crate::lifecycle) fn unavailable(self, work_item_id: &str) -> serde_json::Value {
        serde_json::json!({
            "state": "unavailable",
            "workItemId": work_item_id,
            "step": self.code(),
            "blockingReason": self.reason(),
        })
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct IdleRecord {
    schema_version: u32,
    fingerprint: Digest,
    unchanged_failures: u8,
}

pub(in crate::lifecycle) fn observe_blocker(
    guard: &LifecycleLockGuard,
    root: &Path,
    work_item_id: &str,
    step: PreparedRetryStep,
    summary: &serde_json::Value,
) -> Result<serde_json::Value, ObserverError> {
    guard.require_subject(root, work_item_id)?;
    let repo = repository_id(root).to_string();
    if summary["repositoryId"] != repo || summary["workItemId"] != work_item_id {
        return Err(ObserverError::State {
            path: PathBuf::from(".ai/work-items/active"),
            message: "prepared retry observation is not bound to this Work Item".into(),
        });
    }
    let fingerprint = retry_fingerprint(&repo, work_item_id, step)?;
    let (directory, area) =
        guard
            .private_publication_intents(true)?
            .ok_or_else(|| ObserverError::State {
                path: root.into(),
                message: "prepared retry advisory directory unavailable".into(),
            })?;
    let name = step.record_name(work_item_id);
    let path = area.join(&name);
    let previous = match super::super::super::legacy_closeout_source::read_regular_cap_bounded(
        &directory,
        &name,
        &path,
        RECORD_LIMIT,
    ) {
        Ok(bytes) => {
            let record = serde_json::from_slice::<IdleRecord>(&bytes).map_err(|source| {
                ObserverError::State {
                    path: path.clone(),
                    message: source.to_string(),
                }
            })?;
            if record.schema_version != 1
                || !(1..=unchanged_checkpoint_failure_limit!()).contains(&record.unchanged_failures)
                || (matches!(step, PreparedRetryStep::Preflight)
                    && record.fingerprint != fingerprint)
            {
                return Err(ObserverError::State {
                    path,
                    message: "invalid prepared retry advisory binding".into(),
                });
            }
            Some(record)
        }
        Err(ObserverError::Read { source, .. })
            if source.kind() == std::io::ErrorKind::NotFound =>
        {
            None
        }
        Err(error) => return Err(error),
    };
    let previous_count = previous
        .as_ref()
        .map_or(0, |record| record.unchanged_failures);
    let (paused, unchanged_failures) = prepared_checkpoint_idle_transition!(previous_count);
    guard.require_subject(root, work_item_id)?;
    if previous_count != unchanged_failures {
        let bytes = serde_json::to_vec(&IdleRecord {
            schema_version: 1,
            fingerprint: fingerprint.clone(),
            unchanged_failures,
        })
        .map_err(|source| ObserverError::State {
            path: path.clone(),
            message: source.to_string(),
        })?;
        super::super::super::evidence_store::atomic_replace_cap_strict(
            &directory, &name, &path, &bytes,
        )?;
    }

    let last_effective_progress = summary["lifecycleFacts"]["start"]["recordedAt"]
        .as_str()
        .or_else(|| summary["createdAt"].as_str());
    Ok(serde_json::json!({
        "state": if paused { "paused_no_progress" } else { "observed_blocker" },
        "workItemId": work_item_id,
        "fingerprint": fingerprint,
        "step": step.code(),
        "blockingReason": step.reason(),
        "unchangedFailures": unchanged_failures,
        "remainingAutomaticRetries": unchanged_checkpoint_failure_limit!() - unchanged_failures,
        "lastEffectiveProgressAt": last_effective_progress,
    }))
}

pub(in crate::lifecycle) fn pause_reason(advisory: &serde_json::Value) -> Option<&'static str> {
    match advisory["state"].as_str() {
        Some("observed_blocker") => None,
        Some("paused_no_progress") => Some(
            "The same prepared-start phase made no durable progress. Preserve this Work Item and read its current status; resolve the actual blocker before retrying.",
        ),
        _ => Some(
            "No current durable observation justifies another automatic start. Preserve existing evidence, read current Work Item status, and resolve the reported blocker before retrying.",
        ),
    }
}

pub(super) fn clear_committed_markers(guard: &LifecycleLockGuard, root: &Path, work_item_id: &str) {
    if guard.require_subject(root, work_item_id).is_ok()
        && let Ok(Some((directory, _))) = guard.private_publication_intents(false)
    {
        for step in [PreparedRetryStep::Preflight, PreparedRetryStep::Checkpoint] {
            let _ = directory.remove_file(step.record_name(work_item_id));
        }
    }
}

fn retry_fingerprint(
    repository_id: &str,
    work_item_id: &str,
    step: PreparedRetryStep,
) -> Result<Digest, ObserverError> {
    cockpit_protocol::digest_json(&serde_json::json!({
        "repositoryId": repository_id,
        "workItemId": work_item_id,
        "step": step.code(),
        "blockingReason": step.reason(),
    }))
    .map_err(|source| ObserverError::State {
        path: PathBuf::from(".ai/locks"),
        message: source.to_string(),
    })
}

pub(crate) fn prepared_retry_hold(
    root: &Path,
    work_item_id: &str,
    repository_id: &str,
) -> Result<Option<&'static str>, ObserverError> {
    let pinned = crate::legacy_closeout_source::PinnedRoot::open(root)?;
    let mut directory = pinned.directory()?;
    let mut display = root.to_path_buf();
    for part in [".ai", "locks", ".cockpit-transactions"] {
        display.push(part);
        let Some(next) = crate::evidence_store::open_optional_cap_directory_nofollow(
            &directory, part, &display,
        )?
        else {
            return Ok(None);
        };
        directory = next;
    }
    for step in [PreparedRetryStep::Preflight, PreparedRetryStep::Checkpoint] {
        let name = step.record_name(work_item_id);
        let path = display.join(&name);
        let bytes = match crate::legacy_closeout_source::read_regular_cap_bounded(
            &directory,
            &name,
            &path,
            RECORD_LIMIT,
        ) {
            Ok(bytes) => bytes,
            Err(ObserverError::Read { source, .. })
                if source.kind() == std::io::ErrorKind::NotFound =>
            {
                continue;
            }
            Err(error) => return Err(error),
        };
        let record: IdleRecord =
            serde_json::from_slice(&bytes).map_err(|source| ObserverError::State {
                path: path.clone(),
                message: source.to_string(),
            })?;
        if record.schema_version != 1
            || record.fingerprint != retry_fingerprint(repository_id, work_item_id, step)?
            || !(1..=unchanged_checkpoint_failure_limit!()).contains(&record.unchanged_failures)
        {
            return Err(ObserverError::State {
                path,
                message: "invalid prepared retry advisory binding".into(),
            });
        }
        if prepared_retry_status_holds!(record.unchanged_failures) {
            pinned.require_current()?;
            return Ok(Some(step.reason()));
        }
    }
    pinned.require_current()?;
    Ok(None)
}
