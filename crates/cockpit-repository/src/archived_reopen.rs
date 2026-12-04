use super::*;
use chrono::DateTime;
use serde::{Deserialize, Serialize};
use std::process::Command;

mod github_observation;

pub use github_observation::{GithubQuery, QueryFailure};
use github_observation::{gh_query, github_slug, observe_github, verified_ci_failures};

const TRIGGERS: &[&str] = &[
    "hosted_ci_failure",
    "release_gate_failure",
    "contract_gate_failure",
    "documentation_gate_failure",
    "required_runtime_repair",
];

const MIN_REPAIR_EVIDENCE_BYTES: u64 = 80;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ReopenDecision {
    schema_version: u32,
    decision_id: String,
    work_item_id: String,
    repository_id: String,
    archive_manifest_digest: String,
    trigger: String,
    failure_evidence_refs: Vec<String>,
    release_tag: String,
    actor: String,
    authority_source: String,
    reason: String,
    resume_condition: String,
    decided_at: String,
    runtime_version: String,
    runtime_digest: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    delegation: Option<serde_json::Value>,
}

type FaultHook<'a> = &'a dyn Fn(&str) -> std::io::Result<()>;

fn git_output(root: &Path, args: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn refuse(path: impl Into<PathBuf>, message: impl Into<String>) -> ObserverError {
    ObserverError::State {
        path: path.into(),
        message: message.into(),
    }
}

fn text(value: &str) -> bool {
    !value.trim().is_empty()
}

fn validate_decision(
    root: &Path,
    work_item_id: &str,
    decision: &ReopenDecision,
    runtime: &RuntimeContext,
) -> Result<(), ObserverError> {
    let decisions = root.join(".ai/decisions");
    if decision.schema_version != 1
        || decision.decision_id != "work-item-reopen"
        || decision.work_item_id != work_item_id
        || decision.repository_id != repository_id(root).to_string()
    {
        return Err(refuse(
            decisions,
            "reopen decision identity (schema, decision id, Work Item or repository) is invalid",
        ));
    }
    for (field, value) in [
        ("actor", &decision.actor),
        ("authoritySource", &decision.authority_source),
        ("reason", &decision.reason),
        ("resumeCondition", &decision.resume_condition),
        ("decidedAt", &decision.decided_at),
        ("archiveManifestDigest", &decision.archive_manifest_digest),
    ] {
        if !text(value) {
            return Err(refuse(
                decisions,
                format!("reopen decision field {field} must not be empty"),
            ));
        }
    }
    let decided_at = DateTime::parse_from_rfc3339(&decision.decided_at).map_err(|_| {
        refuse(
            decisions.clone(),
            "reopen decision decidedAt must be an RFC 3339 timestamp",
        )
    })?;
    let now = chrono::Utc::now();
    if decided_at.with_timezone(&chrono::Utc) > now + chrono::Duration::minutes(5) {
        return Err(refuse(
            decisions,
            "reopen decision decidedAt is in the future",
        ));
    }
    if !TRIGGERS.contains(&decision.trigger.as_str()) {
        return Err(refuse(
            decisions,
            format!("reopen trigger must be one of: {}", TRIGGERS.join(", ")),
        ));
    }
    if decision.failure_evidence_refs.is_empty()
        || decision
            .failure_evidence_refs
            .iter()
            .any(|item| !text(item))
    {
        return Err(refuse(
            decisions,
            "reopen requires at least one failure evidence reference",
        ));
    }
    for reference in &decision.failure_evidence_refs {
        if reference.starts_with("https://") {
            continue;
        }
        let relative = Path::new(reference);
        if relative.is_absolute()
            || relative
                .components()
                .any(|part| matches!(part, std::path::Component::ParentDir))
            || !is_regular_non_symlink(&root.join(relative)).unwrap_or(false)
        {
            return Err(refuse(
                decisions,
                format!(
                    "failure evidence `{reference}` must be an https URL or an existing regular \
                     repository file"
                ),
            ));
        }
    }
    if decision.trigger == "required_runtime_repair" {
        let prefix = format!(".ai/evidence/{work_item_id}");
        let statement = decision.failure_evidence_refs.iter().any(|reference| {
            let relative = Path::new(reference);
            (reference.starts_with(&format!("{prefix}/"))
                || reference.starts_with(&format!("{prefix}.")))
                && fs::metadata(root.join(relative))
                    .map(|meta| meta.is_file() && meta.len() >= MIN_REPAIR_EVIDENCE_BYTES)
                    .unwrap_or(false)
        });
        if !statement || decision.delegation.is_some() {
            return Err(refuse(
                decisions,
                format!(
                    "a required_runtime_repair reopen needs a repository evidence file under \
                     {prefix} (at least {MIN_REPAIR_EVIDENCE_BYTES} bytes) that states the \
                     requirement and its source; a URL alone is not enough, and it is never delegated"
                ),
            ));
        }
    }
    if decision.runtime_version != runtime.runtime_version
        || decision.runtime_digest != runtime.runtime_digest.to_string()
    {
        return Err(refuse(
            decisions,
            "reopen decision Runtime identity does not match the executing Runtime",
        ));
    }
    Ok(())
}

fn finish_commit(root: &Path, work_item_id: &str) -> Result<String, ObserverError> {
    let manifest = format!(".ai/work-items/archive/{work_item_id}.archive.json");
    let introduced = git_output(
        root,
        &[
            "log",
            "--diff-filter=A",
            "--format=%H",
            "-n",
            "1",
            "--",
            &manifest,
        ],
    )
    .filter(|commit| !commit.is_empty());
    let Some(commit) = introduced else {
        return git_output(root, &["rev-parse", "HEAD^{commit}"])
            .ok_or_else(|| refuse(root, "cannot resolve HEAD"));
    };
    let parents =
        git_output(root, &["rev-list", "--parents", "-n", "1", &commit]).unwrap_or_default();
    let parents: Vec<&str> = parents.split_whitespace().skip(1).collect();
    match parents.as_slice() {
        [single] => Ok((*single).to_owned()),
        _ => Err(refuse(
            root,
            "the archive commit is not a single-parent child of the finish commit",
        )),
    }
}

fn archive_is_on_default_branch(
    root: &Path,
    work_item_id: &str,
    default_commit: &str,
) -> Result<bool, ObserverError> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["ls-tree", "--name-only", default_commit, "--"])
        .arg(format!(
            ".ai/work-items/archive/{work_item_id}.archive.json"
        ))
        .output()
        .map_err(|error| {
            refuse(
                root,
                format!("cannot start git to read the default branch: {error}"),
            )
        })?;
    if !output.status.success() {
        return Err(refuse(
            root,
            format!(
                "the default branch commit {default_commit} cannot be read ({}); stopping, \
                 because an unreadable branch is not evidence that the archive is unmerged",
                String::from_utf8_lossy(&output.stderr).trim()
            ),
        ));
    }
    Ok(!output.stdout.iter().all(u8::is_ascii_whitespace))
}

fn next_sequence(history_root: &Path) -> Result<u64, ObserverError> {
    let mut highest = 0u64;
    match fs::read_dir(history_root) {
        Ok(entries) => {
            for entry in entries {
                let entry = entry.map_err(|source| ObserverError::Read {
                    path: history_root.into(),
                    source,
                })?;
                if let Some(number) = entry
                    .file_name()
                    .to_str()
                    .and_then(|name| name.parse::<u64>().ok())
                {
                    highest = highest.max(number);
                }
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(source) => {
            return Err(ObserverError::Read {
                path: history_root.into(),
                source,
            });
        }
    }
    Ok(highest + 1)
}

struct Artifact {
    archived: PathBuf,
    active: PathBuf,
    history: PathBuf,
    archived_bytes: Vec<u8>,
    restored_bytes: Vec<u8>,
}

fn rollback(
    created_active: &[PathBuf],
    removed: &[(PathBuf, Vec<u8>)],
    history_dir: &Path,
    hook: FaultHook<'_>,
) -> Result<(), String> {
    let mut errors = Vec::new();
    for (path, bytes) in removed {
        let restored = hook("rollback_restore")
            .map_err(|error| error.to_string())
            .and_then(|()| atomic_write(path, bytes).map_err(|error| error.to_string()))
            .and_then(|()| match fs::read(path) {
                Ok(read) if &read == bytes => Ok(()),
                Ok(_) => Err("restored bytes differ".to_owned()),
                Err(error) => Err(error.to_string()),
            });
        if let Err(error) = restored {
            errors.push(format!("{}: {error}", path.display()));
        }
    }
    if !errors.is_empty() {
        return Err(errors.join("; "));
    }
    for path in created_active {
        if let Err(error) = fs::remove_file(path)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            errors.push(format!("{}: {error}", path.display()));
        }
    }
    if !errors.is_empty() {
        return Err(errors.join("; "));
    }
    fs::remove_dir_all(history_dir).map_err(|error| format!("{}: {error}", history_dir.display()))
}

fn rollback_or_preserve(
    cause: ObserverError,
    created_active: &[PathBuf],
    removed: &[(PathBuf, Vec<u8>)],
    history_dir: &Path,
    hook: FaultHook<'_>,
) -> ObserverError {
    match rollback(created_active, removed, history_dir, hook) {
        Ok(()) => cause,
        Err(restore_error) => refuse(
            history_dir,
            format!(
                "archive migration failed ({cause}) and the automatic restore also failed \
                 ({restore_error}); the original archived bytes are preserved in {} and must be \
                 copied back into .ai/work-items/archive/ before any other command",
                history_dir.display()
            ),
        ),
    }
}

pub fn reopen_archived_work_item(
    root: &Path,
    work_item_id: &str,
    receipt: &serde_json::Value,
    runtime: &RuntimeContext,
) -> Result<serde_json::Value, ObserverError> {
    reopen_with_hook(
        root,
        work_item_id,
        receipt,
        runtime,
        &|_| Ok(()),
        &gh_query,
        false,
    )
}

#[doc(hidden)]
pub fn reopen_archived_work_item_with_test_hooks(
    root: &Path,
    work_item_id: &str,
    receipt: &serde_json::Value,
    runtime: &RuntimeContext,
    hook: FaultHook<'_>,
    query: GithubQuery<'_>,
) -> Result<serde_json::Value, ObserverError> {
    reopen_with_hook(root, work_item_id, receipt, runtime, hook, query, false)
}

fn reopen_with_hook(
    root: &Path,
    work_item_id: &str,
    receipt: &serde_json::Value,
    runtime: &RuntimeContext,
    hook: FaultHook<'_>,
    query: GithubQuery<'_>,
    delegated: bool,
) -> Result<serde_json::Value, ObserverError> {
    validate_work_item_id(work_item_id)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let decision: ReopenDecision = serde_json::from_value(receipt.clone()).map_err(|error| {
        refuse(
            root.join(".ai/decisions"),
            format!("invalid reopen decision: {error}"),
        )
    })?;
    if decision.delegation.is_some() != delegated {
        return Err(refuse(
            root.join(".ai/decisions"),
            "a reopen decision may carry a delegation only when the Runtime decided it itself",
        ));
    }
    validate_decision(&root, work_item_id, &decision, runtime)?;
    let observed = observe_github(&root, work_item_id, &decision.release_tag, query)?;

    let stored = {
        let _lock = acquire_lifecycle_lock(&root, work_item_id)?;
        let active = root.join(".ai/work-items/active");
        let archive = root.join(".ai/work-items/archive");
        let decisions = root.join(".ai/decisions");
        let manifest_path = archive.join(format!("{work_item_id}.archive.json"));
        if !is_regular_non_symlink(&manifest_path).unwrap_or(false) {
            return Err(refuse(
                manifest_path,
                "reopen requires an archived Work Item with a regular archive manifest",
            ));
        }
        let manifest = read_json(&manifest_path)?;
        verify_archive_manifest(&root, work_item_id, &manifest)?;
        if manifest["state"] != serde_json::json!("archived")
            || manifest.get("retirementDisposition").is_some()
            || manifest.get("supersededBy").is_some()
        {
            return Err(refuse(
                manifest_path,
                "only an archived (not retired or superseded) Work Item can be reopened",
            ));
        }
        let manifest_digest = cockpit_protocol::digest_json(&manifest)
            .map_err(|error| refuse(manifest_path.clone(), error.to_string()))?
            .to_string();
        if manifest_digest != decision.archive_manifest_digest {
            return Err(refuse(
                manifest_path,
                format!(
                    "reopen decision binds archive manifest {} but the archive is {manifest_digest}",
                    decision.archive_manifest_digest
                ),
            ));
        }
        for (suffix, why) in [
            ("close.json", "a closed Work Item is terminal"),
            ("retirement.json", "a retired Work Item is terminal"),
            (
                "finalize.json",
                "a recorded provider finalization means the pull request flow completed",
            ),
        ] {
            if fs::symlink_metadata(decisions.join(format!("{work_item_id}.{suffix}"))).is_ok() {
                return Err(refuse(
                    decisions.join(format!("{work_item_id}.{suffix}")),
                    format!("reopen refused: {why}"),
                ));
            }
        }
        if let Some(existing) = load_recovery_decision(&root, work_item_id, None)?
            && matches!(existing.decision.as_str(), "successor" | "supersede")
        {
            return Err(refuse(
                decisions,
                "reopen refused: the Work Item already has a successor or supersede decision",
            ));
        }
        if archive_is_on_default_branch(&root, work_item_id, &observed.default_commit)? {
            return Err(refuse(
                manifest_path,
                "reopen refused: the archive is already on the default branch; merged history is \
                 immutable and can only be superseded",
            ));
        }
        for suffix in ["contract.json", "summary.json"] {
            let path = active.join(format!("{work_item_id}.{suffix}"));
            if fs::symlink_metadata(&path).is_ok() {
                return Err(refuse(
                    path,
                    "reopen refused: the Work Item is already active",
                ));
            }
        }

        let sequence =
            next_sequence(&root.join(format!(".ai/work-items/archive-history/{work_item_id}")))?;
        let history_dir = root.join(format!(
            ".ai/work-items/archive-history/{work_item_id}/{sequence}"
        ));
        let archive_prefix = format!(".ai/work-items/archive/{work_item_id}");
        let active_prefix = format!(".ai/work-items/active/{work_item_id}");
        let mut artifacts = Vec::new();
        let files = manifest["files"].as_object().ok_or_else(|| {
            refuse(
                manifest_path.clone(),
                "archive manifest has no files object",
            )
        })?;
        for (key, value) in files {
            let Some(relative) = key.strip_suffix("Path").and(value.as_str()) else {
                continue;
            };
            let Some(suffix) = relative.strip_prefix(&format!("{archive_prefix}.")) else {
                return Err(refuse(
                    manifest_path.clone(),
                    format!("archive artifact {relative} is outside the Work Item archive"),
                ));
            };
            let archived = archive.join(format!("{work_item_id}.{suffix}"));
            let archived_bytes =
                read_governance_bytes(&archived).map_err(|source| ObserverError::Read {
                    path: archived.clone(),
                    source,
                })?;
            let restored_bytes = String::from_utf8(archived_bytes.clone())
                .map_err(|error| refuse(archived.clone(), error.to_string()))?
                .replace(&archive_prefix, &active_prefix)
                .into_bytes();
            artifacts.push(Artifact {
                archived,
                active: active.join(format!("{work_item_id}.{suffix}")),
                history: history_dir.join(format!("{work_item_id}.{suffix}")),
                archived_bytes,
                restored_bytes,
            });
        }
        if artifacts.is_empty() {
            return Err(refuse(manifest_path, "archive manifest lists no artifacts"));
        }

        if let Some(parent) = history_dir.parent() {
            fs::create_dir_all(parent).map_err(|source| ObserverError::Read {
                path: parent.into(),
                source,
            })?;
        }
        fs::create_dir(&history_dir).map_err(|source| ObserverError::Read {
            path: history_dir.clone(),
            source,
        })?;
        let mut created_active: Vec<PathBuf> = Vec::new();
        let mut removed: Vec<(PathBuf, Vec<u8>)> = Vec::new();
        let outcome = (|| -> Result<(), ObserverError> {
            let manifest_bytes =
                read_governance_bytes(&manifest_path).map_err(|source| ObserverError::Read {
                    path: manifest_path.clone(),
                    source,
                })?;
            atomic_write(
                &history_dir.join(format!("{work_item_id}.archive.json")),
                &manifest_bytes,
            )?;
            for artifact in &artifacts {
                atomic_write(&artifact.history, &artifact.archived_bytes)?;
                let copied = read_governance_bytes(&artifact.history).map_err(|source| {
                    ObserverError::Read {
                        path: artifact.history.clone(),
                        source,
                    }
                })?;
                if copied != artifact.archived_bytes {
                    return Err(refuse(
                        artifact.history.clone(),
                        "history copy does not match the archived bytes",
                    ));
                }
            }
            fs::create_dir_all(&active).map_err(|source| ObserverError::Read {
                path: active.clone(),
                source,
            })?;
            for artifact in &artifacts {
                if fs::symlink_metadata(&artifact.active).is_ok() {
                    return Err(refuse(
                        artifact.active.clone(),
                        "an active artifact already exists and is never overwritten",
                    ));
                }
                atomic_write(&artifact.active, &artifact.restored_bytes)?;
                created_active.push(artifact.active.clone());
            }
            for artifact in &artifacts {
                fs::remove_file(&artifact.archived).map_err(|source| ObserverError::Read {
                    path: artifact.archived.clone(),
                    source,
                })?;
                removed.push((artifact.archived.clone(), artifact.archived_bytes.clone()));
            }
            fs::remove_file(&manifest_path).map_err(|source| ObserverError::Read {
                path: manifest_path.clone(),
                source,
            })?;
            removed.push((manifest_path.clone(), manifest_bytes));
            hook("after_archive_removed").map_err(|source| ObserverError::Read {
                path: manifest_path.clone(),
                source,
            })?;
            Ok(())
        })();
        if let Err(error) = outcome {
            return Err(rollback_or_preserve(
                error,
                &created_active,
                &removed,
                &history_dir,
                hook,
            ));
        }

        let mut stored = serde_json::to_value(&decision)
            .map_err(|error| refuse(root.join(".ai/decisions"), error.to_string()))?;
        stored["sequence"] = serde_json::json!(sequence);
        stored["observed"] = serde_json::json!({
            "repository": observed.repository,
            "defaultBranch": {"ref": observed.default_ref, "commit": observed.default_commit},
            "releaseTag": decision.release_tag,
            "releaseLookup": "not_found",
            "tagCommit": observed.tag_commit,
            "observedAt": now(),
        });
        stored["historyPath"] = serde_json::json!(repository_relative_path(&root, &history_dir));
        stored["restoredArtifacts"] = serde_json::Value::Array(
            artifacts
                .iter()
                .map(|artifact| {
                    serde_json::json!({
                        "path": repository_relative_path(&root, &artifact.active),
                        "archivedDigest": Digest::sha256_bytes(&artifact.archived_bytes).to_string(),
                        "restoredDigest": Digest::sha256_bytes(&artifact.restored_bytes).to_string(),
                    })
                })
                .collect(),
        );
        stored["recordedAt"] = serde_json::json!(now());
        let digest = cockpit_protocol::digest_json(&stored)
            .map_err(|error| refuse(root.join(".ai/decisions"), error.to_string()))?
            .to_string();
        let receipt_path = decisions.join(format!(
            "{work_item_id}.reopen.{}.json",
            digest.strip_prefix("sha256:").unwrap_or(&digest)
        ));
        if let Err(error) = fs::create_dir_all(&decisions)
            .map_err(|source| ObserverError::Read {
                path: decisions.clone(),
                source,
            })
            .and_then(|()| atomic_json(&receipt_path, &stored))
        {
            return Err(rollback_or_preserve(
                error,
                &created_active,
                &removed,
                &history_dir,
                hook,
            ));
        }
        let _ = fs::remove_file(root.join(".ai/knowledge/index.json"));
        (stored, receipt_path, digest)
    };
    let (stored, receipt_path, receipt_digest) = stored;

    let retried = (|| -> Result<serde_json::Value, ObserverError> {
        hook("before_retry").map_err(|source| ObserverError::Read {
            path: root.join(".ai/decisions"),
            source,
        })?;
        let active = root.join(".ai/work-items/active");
        let contract = read_json(&active.join(format!("{work_item_id}.contract.json")))?;
        let summary = read_json(&active.join(format!("{work_item_id}.summary.json")))?;
        let digest_of = |value: &serde_json::Value, path: &Path| {
            cockpit_protocol::digest_json(value)
                .map(|digest| digest.to_string())
                .map_err(|error| refuse(path.to_path_buf(), error.to_string()))
        };
        let mut retry = serde_json::json!({
            "schemaVersion": 1,
            "decisionId": "work-item-recovery",
            "decision": "retry",
            "workItemId": work_item_id,
            "predecessorWorkItemId": work_item_id,
            "repositoryId": decision.repository_id,
            "predecessorContractDigest": digest_of(&contract, &active)?,
            "predecessorSummaryDigest": digest_of(&summary, &active)?,
            "actor": decision.actor,
            "authoritySource": decision.authority_source,
            "reason": format!("Reopen archived Work Item after {}: {}", decision.trigger, decision.reason),
            "resumeCondition": decision.resume_condition,
            "evidenceRefs": decision.failure_evidence_refs,
            "policyRefs": [],
            "decidedAt": decision.decided_at,
            "runtimeVersion": decision.runtime_version,
            "runtimeDigest": decision.runtime_digest,
        });
        let outcome_path = active.join(format!("{work_item_id}.outcome.json"));
        if fs::symlink_metadata(&outcome_path).is_ok() {
            retry["predecessorOutcomeDigest"] =
                serde_json::json!(digest_of(&read_json(&outcome_path)?, &outcome_path)?);
        }
        let events_path = active.join(format!("{work_item_id}.events.jsonl"));
        if fs::symlink_metadata(&events_path).is_ok() {
            let bytes =
                read_governance_bytes(&events_path).map_err(|source| ObserverError::Read {
                    path: events_path.clone(),
                    source,
                })?;
            retry["predecessorEventsDigest"] =
                serde_json::json!(Digest::sha256_bytes(&bytes).to_string());
        }
        record_recovery_decision(&root, work_item_id, &retry, runtime)
    })();
    let (lifecycle, recovery, retry_error) = match retried {
        Ok(recovery) => ("checkpointed", recovery, serde_json::Value::Null),
        Err(error) => (
            "restored_retry_pending",
            serde_json::Value::Null,
            serde_json::json!(error.to_string()),
        ),
    };
    let next_action = if retry_error.is_null() {
        serde_json::Value::Null
    } else {
        serde_json::json!(
            "The Work Item is active again and its archive history and reopen receipt are \
             intact. Remove the cause and apply a `retry` decision with `work-item recover`."
        )
    };
    Ok(serde_json::json!({
        "workItemId": work_item_id,
        "state": "reopened",
        "sequence": stored["sequence"],
        "historyPath": stored["historyPath"],
        "receiptPath": repository_relative_path(&root, &receipt_path),
        "receiptDigest": receipt_digest,
        "lifecycle": lifecycle,
        "recovery": recovery,
        "retryError": retry_error,
        "nextAction": next_action,
    }))
}

const DELEGATED_TRIGGERS: &[&str] = &["hosted_ci_failure"];
const MAX_DELEGATION_DAYS: i64 = 14;
const MAX_DELEGATED_REOPENS: u32 = 5;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ReopenDelegation {
    schema_version: u32,
    decision_id: String,
    work_item_id: String,
    repository_id: String,
    release_tag: String,
    triggers: Vec<String>,
    max_reopens: u32,
    expires_at: String,
    actor: String,
    authority_source: String,
    reason: String,
    decided_at: String,
    runtime_version: String,
    runtime_digest: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    scope_review: Option<ScopeReviewGrant>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ScopeReviewGrant {
    allowed_scope_patterns: Vec<String>,
    max_paths_per_amendment: u32,
    max_reviews: u32,
}

fn delegation_files(root: &Path, work_item_id: &str) -> Result<Vec<PathBuf>, ObserverError> {
    let decisions = root.join(".ai/decisions");
    let prefix = format!("{work_item_id}.reopen-delegation.");
    let mut files = Vec::new();
    let entries = match fs::read_dir(&decisions) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(files),
        Err(source) => {
            return Err(ObserverError::Read {
                path: decisions,
                source,
            });
        }
    };
    for entry in entries {
        let entry = entry.map_err(|source| ObserverError::Read {
            path: decisions.clone(),
            source,
        })?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with(&prefix) && name.ends_with(".json") {
            files.push(entry.path());
        }
    }
    files.sort();
    Ok(files)
}

fn validate_delegation(
    root: &Path,
    work_item_id: &str,
    delegation: &ReopenDelegation,
    runtime: &RuntimeContext,
    check_runtime: bool,
) -> Result<chrono::DateTime<chrono::Utc>, ObserverError> {
    let decisions = root.join(".ai/decisions");
    if delegation.schema_version != 1
        || delegation.decision_id != "work-item-reopen-delegation"
        || delegation.work_item_id != work_item_id
        || delegation.repository_id != repository_id(root).to_string()
    {
        return Err(refuse(
            decisions,
            "reopen delegation identity (schema, decision id, Work Item or repository) is invalid",
        ));
    }
    for (field, value) in [
        ("actor", &delegation.actor),
        ("authoritySource", &delegation.authority_source),
        ("reason", &delegation.reason),
        ("releaseTag", &delegation.release_tag),
    ] {
        if !text(value) {
            return Err(refuse(
                decisions,
                format!("reopen delegation field {field} must not be empty"),
            ));
        }
    }
    let tag_ok = delegation.release_tag.len() <= 64
        && !delegation.release_tag.starts_with('-')
        && delegation
            .release_tag
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    if !tag_ok {
        return Err(refuse(decisions, "delegation releaseTag is malformed"));
    }
    if (delegation.triggers.is_empty() && delegation.scope_review.is_none())
        || delegation
            .triggers
            .iter()
            .any(|trigger| !DELEGATED_TRIGGERS.contains(&trigger.as_str()))
    {
        return Err(refuse(
            decisions,
            format!(
                "a delegation may only cover: {}",
                DELEGATED_TRIGGERS.join(", ")
            ),
        ));
    }
    if delegation.max_reopens == 0 || delegation.max_reopens > MAX_DELEGATED_REOPENS {
        return Err(refuse(
            decisions,
            format!("delegation maxReopens must be 1..={MAX_DELEGATED_REOPENS}"),
        ));
    }
    if let Some(grant) = &delegation.scope_review {
        validate_scope_review_grant(&decisions, grant)?;
    }
    let now = chrono::Utc::now();
    let decided_at = DateTime::parse_from_rfc3339(&delegation.decided_at)
        .map_err(|_| refuse(decisions.clone(), "delegation decidedAt must be RFC 3339"))?
        .with_timezone(&chrono::Utc);
    let expires_at = DateTime::parse_from_rfc3339(&delegation.expires_at)
        .map_err(|_| refuse(decisions.clone(), "delegation expiresAt must be RFC 3339"))?
        .with_timezone(&chrono::Utc);
    if decided_at > now + chrono::Duration::minutes(5) {
        return Err(refuse(decisions, "delegation decidedAt is in the future"));
    }
    if expires_at <= decided_at
        || expires_at > decided_at + chrono::Duration::days(MAX_DELEGATION_DAYS)
    {
        return Err(refuse(
            decisions,
            format!(
                "delegation must expire after it is decided and within {MAX_DELEGATION_DAYS} days"
            ),
        ));
    }
    if check_runtime
        && (delegation.runtime_version != runtime.runtime_version
            || delegation.runtime_digest != runtime.runtime_digest.to_string())
    {
        return Err(refuse(
            decisions,
            "delegation Runtime identity does not match the executing Runtime",
        ));
    }
    Ok(expires_at)
}

pub fn record_reopen_delegation(
    root: &Path,
    work_item_id: &str,
    receipt: &serde_json::Value,
    runtime: &RuntimeContext,
) -> Result<serde_json::Value, ObserverError> {
    validate_work_item_id(work_item_id)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let delegation: ReopenDelegation =
        serde_json::from_value(receipt.clone()).map_err(|error| {
            refuse(
                root.join(".ai/decisions"),
                format!("invalid reopen delegation: {error}"),
            )
        })?;
    let expires_at = validate_delegation(&root, work_item_id, &delegation, runtime, true)?;
    if expires_at <= chrono::Utc::now() {
        return Err(refuse(
            root.join(".ai/decisions"),
            "the delegation is already expired",
        ));
    }
    let _lock = acquire_lifecycle_lock(&root, work_item_id)?;
    let decisions = root.join(".ai/decisions");
    let known = ["contract.json", "archive.json"].iter().any(|suffix| {
        is_regular_non_symlink(
            &root
                .join(".ai/work-items/active")
                .join(format!("{work_item_id}.{suffix}")),
        )
        .unwrap_or(false)
            || is_regular_non_symlink(
                &root
                    .join(".ai/work-items/archive")
                    .join(format!("{work_item_id}.{suffix}")),
            )
            .unwrap_or(false)
    });
    if !known {
        return Err(refuse(
            decisions,
            "a reopen delegation needs an existing Work Item",
        ));
    }
    for suffix in ["close.json", "retirement.json", "finalize.json"] {
        if fs::symlink_metadata(decisions.join(format!("{work_item_id}.{suffix}"))).is_ok() {
            return Err(refuse(
                decisions.join(format!("{work_item_id}.{suffix}")),
                "a delegation cannot cover a Work Item that is already closed, retired or finalized",
            ));
        }
    }
    let digest = cockpit_protocol::digest_json(receipt)
        .map_err(|error| refuse(decisions.clone(), error.to_string()))?
        .to_string();
    let path = decisions.join(format!(
        "{work_item_id}.reopen-delegation.{}.json",
        digest.strip_prefix("sha256:").unwrap_or(&digest)
    ));
    if fs::symlink_metadata(&path).is_ok() {
        return Err(refuse(path, "this delegation is already recorded"));
    }
    fs::create_dir_all(&decisions).map_err(|source| ObserverError::Read {
        path: decisions.clone(),
        source,
    })?;
    atomic_json(&path, receipt)?;
    Ok(serde_json::json!({
        "workItemId": work_item_id,
        "delegationPath": repository_relative_path(&root, &path),
        "delegationDigest": digest,
        "releaseTag": delegation.release_tag,
        "maxReopens": delegation.max_reopens,
        "expiresAt": delegation.expires_at,
    }))
}

fn current_delegation(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
) -> Result<(ReopenDelegation, PathBuf, String), ObserverError> {
    let decisions = root.join(".ai/decisions");
    let mut valid = Vec::new();
    for path in delegation_files(root, work_item_id)? {
        if !is_regular_non_symlink(&path).unwrap_or(false) {
            continue;
        }
        let value = read_json(&path)?;
        let digest = cockpit_protocol::digest_json(&value)
            .map_err(|error| refuse(path.clone(), error.to_string()))?
            .to_string();
        let name_ok = path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| {
                name == format!(
                    "{work_item_id}.reopen-delegation.{}.json",
                    digest.strip_prefix("sha256:").unwrap_or(&digest)
                )
            });
        if !name_ok {
            continue;
        }
        let Ok(delegation) = serde_json::from_value::<ReopenDelegation>(value) else {
            continue;
        };
        let Ok(expires_at) = validate_delegation(root, work_item_id, &delegation, runtime, false)
        else {
            continue;
        };
        if expires_at > chrono::Utc::now() {
            valid.push((delegation, path, digest));
        }
    }
    match valid.len() {
        1 => Ok(valid.remove(0)),
        0 => Err(refuse(
            decisions,
            "no valid, unexpired reopen delegation exists for this Work Item; a human decision is \
             required (record one with `work-item reopen-delegate`, or supply a reopen decision)",
        )),
        _ => Err(refuse(
            decisions,
            "more than one valid reopen delegation exists; the authority is ambiguous",
        )),
    }
}

fn delegated_reopen(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
    hook: FaultHook<'_>,
    query: GithubQuery<'_>,
) -> Result<serde_json::Value, ObserverError> {
    validate_work_item_id(work_item_id)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let (delegation, delegation_path, delegation_digest) =
        current_delegation(&root, work_item_id, runtime)?;
    let decisions = root.join(".ai/decisions");
    if !delegation
        .triggers
        .iter()
        .any(|trigger| trigger == "hosted_ci_failure")
    {
        return Err(refuse(
            decisions,
            "the delegation does not cover hosted CI failures",
        ));
    }
    let mut used = 0u32;
    if let Ok(entries) = fs::read_dir(&decisions) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with(&format!("{work_item_id}.reopen."))
                && name.ends_with(".json")
                && let Ok(value) = read_json(&entry.path())
                && value["delegation"]["digest"] == serde_json::json!(delegation_digest)
            {
                used += 1;
            }
        }
    }
    if used >= delegation.max_reopens {
        return Err(refuse(
            decisions,
            format!(
                "the delegation allows {} reopen(s) and {used} were already used; a new human \
                 decision is required",
                delegation.max_reopens
            ),
        ));
    }
    let manifest_rel = format!(".ai/work-items/archive/{work_item_id}.archive.json");
    let manifest_path = root.join(&manifest_rel);
    if !is_regular_non_symlink(&manifest_path).unwrap_or(false) {
        return Err(refuse(
            manifest_path,
            "reopen requires an archived Work Item with a regular archive manifest",
        ));
    }
    let head = git_output(&root, &["rev-parse", "HEAD^{commit}"])
        .ok_or_else(|| refuse(&root, "cannot resolve HEAD"))?;
    let committed = git_output(
        &root,
        &["ls-tree", "--name-only", &head, "--", &manifest_rel],
    )
    .is_some_and(|listing| !listing.trim().is_empty());
    if !committed {
        return Err(refuse(
            &root,
            "the archive is not committed at HEAD, so no hosted CI result can describe it",
        ));
    }
    let slug = github_slug(&root)?;
    let failures = verified_ci_failures(&root, &slug, &head, query)?;
    let manifest = read_json(&manifest_path)?;
    let manifest_digest = cockpit_protocol::digest_json(&manifest)
        .map_err(|error| refuse(manifest_path.clone(), error.to_string()))?
        .to_string();
    let delegation_ref = repository_relative_path(&root, &delegation_path);
    let decision = serde_json::json!({
        "schemaVersion": 1,
        "decisionId": "work-item-reopen",
        "workItemId": work_item_id,
        "repositoryId": repository_id(&root).to_string(),
        "archiveManifestDigest": manifest_digest,
        "trigger": "hosted_ci_failure",
        "failureEvidenceRefs": failures,
        "releaseTag": delegation.release_tag,
        "actor": "runtime:delegated-reopen",
        "authoritySource": format!(
            "{delegation_ref}@{delegation_digest} (delegated by {}: {})",
            delegation.actor, delegation.authority_source
        ),
        "reason": format!(
            "Reopen under the standing delegation after a verified hosted CI failure for commit {head}"
        ),
        "resumeCondition": "The failure is repaired in the same Work Item and re-verified; scope \
            changes still need their own review, and no tag or Release is touched",
        "decidedAt": now(),
        "runtimeVersion": runtime.runtime_version,
        "runtimeDigest": runtime.runtime_digest.to_string(),
        "delegation": {
            "path": delegation_ref,
            "digest": delegation_digest,
            "actor": delegation.actor,
            "authoritySource": delegation.authority_source,
            "decidedAt": delegation.decided_at,
            "expiresAt": delegation.expires_at,
            "maxReopens": delegation.max_reopens,
            "headCommit": head,
        },
    });
    reopen_with_hook(&root, work_item_id, &decision, runtime, hook, query, true)
}

pub fn reopen_archived_work_item_delegated(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
) -> Result<serde_json::Value, ObserverError> {
    delegated_reopen(root, work_item_id, runtime, &|_| Ok(()), &gh_query)
}

#[doc(hidden)]
pub fn reopen_archived_work_item_delegated_with_test_hooks(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
    hook: FaultHook<'_>,
    query: GithubQuery<'_>,
) -> Result<serde_json::Value, ObserverError> {
    delegated_reopen(root, work_item_id, runtime, hook, query)
}

const RUNTIME_ADDED_CAPABILITIES: &[&str] = &[
    "work-item-contract-amendment",
    "work-item-environment-drift",
];
const PROTECTED_SAMPLES: &[&str] = &[
    ".ai/decisions/sample.json",
    ".ai/work-items/active/sample.contract.json",
    ".github/workflows/sample.yml",
];

fn validate_scope_review_grant(
    decisions: &Path,
    grant: &ScopeReviewGrant,
) -> Result<(), ObserverError> {
    let patterns = &grant.allowed_scope_patterns;
    if patterns.is_empty() || patterns.len() > 20 {
        return Err(refuse(
            decisions,
            "a scope review grant needs 1..=20 allowedScopePatterns",
        ));
    }
    if grant.max_paths_per_amendment == 0
        || grant.max_paths_per_amendment > 20
        || grant.max_reviews == 0
        || grant.max_reviews > 10
    {
        return Err(refuse(
            decisions,
            "scope review limits must be maxPathsPerAmendment 1..=20 and maxReviews 1..=10",
        ));
    }
    for pattern in patterns {
        let trimmed = pattern.trim();
        let too_broad = matches!(trimmed, "" | "*" | "**" | "./**" | "/**");
        if too_broad
            || trimmed != pattern
            || scope_pattern_is_unsafe(trimmed)
            || PROTECTED_SAMPLES
                .iter()
                .any(|sample| scope_pattern_matches_path(trimmed, sample) != Some(false))
        {
            return Err(refuse(
                decisions,
                format!(
                    "scope review pattern `{pattern}` is too broad, unsafe, or reaches governance \
                     or CI configuration"
                ),
            ));
        }
    }
    Ok(())
}

fn scope_review(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
) -> Result<serde_json::Value, ObserverError> {
    validate_work_item_id(work_item_id)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let decisions = root.join(".ai/decisions");
    let active = root.join(".ai/work-items/active");
    let summary_path = active.join(format!("{work_item_id}.summary.json"));
    let contract_path = active.join(format!("{work_item_id}.contract.json"));
    let summary = read_json(&summary_path)?;
    let contract = read_json(&contract_path)?;
    if summary["state"] != serde_json::json!("checkpointed") {
        return Err(refuse(
            summary_path,
            "a delegated scope review applies only to a checkpointed Work Item",
        ));
    }
    let (delegation, delegation_path, delegation_digest) =
        current_delegation(&root, work_item_id, runtime)?;
    let Some(grant) = delegation.scope_review.clone() else {
        return Err(refuse(
            decisions,
            "the delegation carries no scope review grant; a human review is required",
        ));
    };
    let mut used = 0u32;
    if let Ok(entries) = fs::read_dir(&decisions) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with(&format!("{work_item_id}.preflight-review"))
                && name.ends_with(".json")
                && let Ok(value) = read_json(&entry.path())
                && value["reason"]
                    .as_str()
                    .is_some_and(|reason| reason.contains(&delegation_digest))
            {
                used += 1;
            }
        }
    }
    if used >= grant.max_reviews {
        return Err(refuse(
            decisions,
            format!(
                "the delegation allows {} scope review(s) and {used} were already used",
                grant.max_reviews
            ),
        ));
    }
    let history = read_work_item_contract_amendments(&root, work_item_id)?;
    let Some(amendment) = history.last() else {
        return Err(refuse(
            decisions,
            "the Work Item has no Contract amendment to review",
        ));
    };
    let current_digest = amendment.new_contract_digest.to_string();
    if amendment.delegated_review.is_some() {
        return Err(refuse(
            decisions,
            "this amendment already carries a development review; use the normal path",
        ));
    }
    let out_of_scope: Vec<String> = contract["outOfScope"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    let mut added_paths = Vec::new();
    for change in &amendment.changed_values {
        let additive = matches!(
            change.operation,
            cockpit_protocol::ContractAmendmentOperation::Add
        );
        let capabilities_set = matches!(
            change.operation,
            cockpit_protocol::ContractAmendmentOperation::Add
                | cockpit_protocol::ContractAmendmentOperation::Set
        );
        if change.path == "/scope" && additive {
            match added_items(&change.new_value, &change.old_value) {
                Some(fresh) => added_paths.extend(fresh),
                None => {
                    return Err(refuse(
                        decisions,
                        "the scope amendment is not a plain list of paths; a human review is required",
                    ));
                }
            }
        } else if change.path == "/requiredRuntimeCapabilities"
            && capabilities_set
            && added_items(&change.new_value, &None).is_some_and(|items| {
                items
                    .iter()
                    .all(|item| RUNTIME_ADDED_CAPABILITIES.contains(&item.as_str()))
            })
        {
        } else {
            return Err(refuse(
                decisions,
                format!(
                    "the amendment changes `{}` beyond additive scope paths; that is outside \
                     the delegated review boundary and needs a human",
                    change.path
                ),
            ));
        }
    }
    if added_paths.is_empty() || added_paths.len() > grant.max_paths_per_amendment as usize {
        return Err(refuse(
            decisions,
            format!(
                "the amendment adds {} path(s); the grant allows 1..={}",
                added_paths.len(),
                grant.max_paths_per_amendment
            ),
        ));
    }
    for path in &added_paths {
        let concrete = !scope_pattern_has_glob(path) && !scope_pattern_is_unsafe(path);
        let allowed = grant
            .allowed_scope_patterns
            .iter()
            .any(|pattern| scope_pattern_matches_path(pattern, path) == Some(true));
        let excluded = out_of_scope
            .iter()
            .any(|pattern| scope_pattern_matches_path(pattern, path) != Some(false));
        if !concrete || !allowed || excluded {
            return Err(refuse(
                decisions,
                format!(
                    "added path `{path}` is not a concrete path inside the granted patterns, or \
                     it touches an out-of-scope area; a human review is required"
                ),
            ));
        }
    }
    if summary["preflightContractDigest"].as_str() != Some(current_digest.as_str())
        || !matches!(summary["preflightState"].as_str(), Some("green" | "yellow"))
    {
        return Err(refuse(
            summary_path,
            "the latest preflight is missing, stale, or red for the amended Contract; refresh the preflight",
        ));
    }
    let delegation_ref = repository_relative_path(&root, &delegation_path);
    let evidence = serde_json::json!({"decisionEvidence": {
        "schemaVersion": 1,
        "decisionId": "contract-preflight-review",
        "decision": "confirm_review",
        "workItemId": work_item_id,
        "repositoryId": repository_id(&root).to_string(),
        "contractDigest": current_digest,
        "preflightDecisionDigest": summary["preflightDecisionDigest"],
        "repositorySnapshotDigest": summary["preflightRepositorySnapshotDigest"],
        "recordedAt": now(),
        "recordedBy": "runtime:delegated-scope-review",
        "reason": format!(
            "Ordinary scope addition ({}) reviewed by the Runtime under {delegation_ref}@{delegation_digest}, \
             delegated by {} ({}). This is a review of the amended plan, not evidence that any \
             check passed, and it is not a decision recorded by the delegator.",
            added_paths.join(", "), delegation.actor, delegation.authority_source
        ),
    }});
    record_work_item_governance_controls(&root, work_item_id, &evidence)?;
    Ok(serde_json::json!({
        "workItemId": work_item_id,
        "state": "scope_review_recorded",
        "contractDigest": current_digest,
        "addedPaths": added_paths,
        "delegationPath": delegation_ref,
        "delegationDigest": delegation_digest,
    }))
}

pub fn review_scope_amendment_delegated(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
) -> Result<serde_json::Value, ObserverError> {
    scope_review(root, work_item_id, runtime)
}

fn added_items(
    new: &Option<serde_json::Value>,
    old: &Option<serde_json::Value>,
) -> Option<Vec<String>> {
    let new = new.as_ref()?.as_array()?;
    let old: Vec<&str> = old
        .as_ref()
        .and_then(|value| value.as_array())
        .map(|items| items.iter().filter_map(|item| item.as_str()).collect())
        .unwrap_or_default();
    let mut fresh = Vec::new();
    for item in new {
        let item = item.as_str()?;
        if !old.contains(&item) {
            fresh.push(item.to_owned());
        }
    }
    Some(fresh)
}
