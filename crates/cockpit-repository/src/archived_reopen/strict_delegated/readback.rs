use super::*;
use legacy_closeout_source::{PinnedRoot, directory_identity, read_regular_cap_bounded};

pub(super) fn physical_checkout(root: &Path) -> Result<Digest, ObserverError> {
    let unavailable = || {
        refuse(
            root,
            "cannot prove the exact registered physical checkout and Git-admin identity",
        )
    };
    let git = cockpit_git::GitRepository::discover(root).map_err(|_| unavailable())?;
    let topology = git.topology().map_err(|_| unavailable())?;
    if topology.worktree_path != root
        || topology.repository_root != root
        || crate::resource_lifecycle::git_worktree_records(root)?
            .into_iter()
            .filter_map(|entry| fs::canonicalize(entry.path?).ok())
            .filter(|checkout| checkout == root)
            .count()
            != 1
    {
        return Err(unavailable());
    }
    let roots = [
        root,
        topology.git_dir.as_path(),
        topology.common_dir.as_path(),
    ];
    let pinned = roots
        .map(PinnedRoot::open)
        .into_iter()
        .collect::<Result<Vec<_>, _>>()?;
    let ids = roots
        .iter()
        .zip(&pinned)
        .map(|(path, pin)| directory_identity(path, &pin.directory()?))
        .collect::<Result<Vec<_>, _>>()?;
    if git.topology().map_err(|_| unavailable())? != topology {
        return Err(unavailable());
    }
    for pin in &pinned {
        pin.require_current()?;
    }
    digest_json(&json!({"checkout":ids[0], "gitAdmin":ids[1], "gitCommon":ids[2]}))
        .map_err(|error| refuse(root, error.to_string()))
}

pub(super) struct ReopenRecord {
    path: String,
    body: Value,
    digest: Digest,
}

pub(super) fn records(root: &Path, wi: &str) -> Result<Vec<ReopenRecord>, ObserverError> {
    let pinned = PinnedRoot::open(root)?;
    let ai_path = root.join(".ai");
    let path = ai_path.join("decisions");
    let ai = open_cap_directory_nofollow_strict(&pinned.directory()?, ".ai", &ai_path)?;
    let decisions = open_cap_directory_nofollow_strict(&ai, "decisions", &path)?;
    let identity = directory_identity(&path, &decisions)?;
    let prefix = format!("{wi}.reopen.");
    let read = |source| ObserverError::Read {
        path: path.clone(),
        source,
    };
    let mut found = Vec::new();
    for (index, entry) in decisions.entries().map_err(read)?.enumerate() {
        if index >= 65_536 || found.len() >= 256 {
            return Err(refuse(
                &path,
                "reopen decision inventory exceeds the bounded custody check",
            ));
        }
        let name = entry.map_err(read)?.file_name();
        let name = name.to_string_lossy();
        let Some(key) = name
            .strip_prefix(&prefix)
            .and_then(|entry| entry.strip_suffix(".json"))
        else {
            continue;
        };
        let bytes =
            read_regular_cap_bounded(&decisions, &name, &path.join(name.as_ref()), 1024 * 1024)?;
        reject_duplicate_json_keys(&bytes).map_err(|error| refuse(&path, error))?;
        let body: Value =
            serde_json::from_slice(&bytes).map_err(|error| refuse(&path, error.to_string()))?;
        let digest = digest_json(&body).map_err(|error| refuse(&path, error.to_string()))?;
        if digest.as_str().strip_prefix("sha256:") != Some(key)
            || body["workItemId"] != wi
            || body["repositoryId"] != repository_id(root).to_string()
            || body["decisionId"] != "work-item-reopen"
        {
            return Err(refuse(
                &path,
                "reopen decision body, name digest or subject is inconsistent",
            ));
        }
        let mut decision = body.clone();
        let object = decision
            .as_object_mut()
            .ok_or_else(|| refuse(&path, "invalid stored reopen decision shape"))?;
        for metadata in [
            "sequence",
            "observed",
            "historyPath",
            "restoredArtifacts",
            "recordedAt",
            "strictDecisionAuthorization",
            "strictAuthorizationCheckedAt",
        ] {
            object.remove(metadata);
        }
        let typed: ReopenDecision = serde_json::from_value(decision).map_err(|error| {
            refuse(
                &path,
                format!("invalid stored reopen decision shape: {error}"),
            )
        })?;
        if typed.schema_version != 1
            || typed.delegation.is_some_and(|delegation| {
                delegation["digest"]
                    .as_str()
                    .and_then(|value| value.parse::<Digest>().ok())
                    .is_none()
            })
        {
            return Err(refuse(
                &path,
                "stored reopen decision has invalid delegation quota evidence",
            ));
        }
        found.push(ReopenRecord {
            path: format!(".ai/decisions/{name}"),
            body,
            digest,
        });
    }
    pinned.require_current()?;
    let current_ai = open_cap_directory_nofollow_strict(&pinned.directory()?, ".ai", &ai_path)?;
    let current = open_cap_directory_nofollow_strict(&current_ai, "decisions", &path)?;
    if directory_identity(&path, &current)? != identity {
        return Err(refuse(
            &path,
            "reopen decision custody changed while reading",
        ));
    }
    Ok(found)
}

pub(super) fn used(root: &Path, wi: &str, delegation: &str) -> Result<usize, ObserverError> {
    Ok(records(root, wi)?
        .iter()
        .filter(|record| record.body["delegation"]["digest"] == delegation)
        .count())
}

fn original_manifest(root: &Path, head: &str, relative: &str) -> Result<Vec<u8>, ObserverError> {
    let failure = || {
        refuse(
            root,
            "original committed archive manifest cannot be independently verified",
        )
    };
    let git = cockpit_git::GitRepository::discover(root).map_err(|_| failure())?;
    let tree = git
        .committed_path_bounded(head, relative, 4096)
        .map_err(|_| failure())?;
    if !tree.success {
        return Err(failure());
    }
    let raw = tree.stdout.strip_suffix(&[0]).ok_or_else(failure)?;
    let entry = std::str::from_utf8(raw).map_err(|_| failure())?;
    let (meta, name) = entry.split_once('\t').ok_or_else(failure)?;
    let mut fields = meta.split_ascii_whitespace();
    if name != relative
        || !matches!(fields.next(), Some("100644" | "100755"))
        || fields.next() != Some("blob")
    {
        return Err(failure());
    }
    let oid = fields.next().ok_or_else(failure)?;
    if fields.next().is_some() {
        return Err(failure());
    }
    let blob = git
        .blob_bounded(oid, 8 * 1024 * 1024)
        .map_err(|_| failure())?;
    if !blob.success {
        return Err(failure());
    }
    Ok(blob.stdout)
}

fn replay_read(
    root: &Path,
    wi: &str,
    target: &DelegatedReopenTargetIntent,
    input: &Value,
    runtime: &RuntimeContext,
    caller: &TaskAuthorizationCaller,
) -> Result<Option<Value>, ObserverError> {
    let archive_name = format!("{wi}.archive.json");
    let archive_prefix = ".ai/work-items/archive";
    let original_path = format!("{archive_prefix}/{archive_name}");
    let original = root.join(&original_path);
    match fs::symlink_metadata(&original) {
        Ok(_) => return Ok(None),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(source) => {
            return Err(ObserverError::Read {
                path: original,
                source,
            });
        }
    }
    let matches = |body: &Value| {
        input.as_object().is_some_and(|fields| {
            fields
                .iter()
                .all(|(key, original)| body.get(key) == Some(original))
        })
    };
    let mut eligible = records(root, wi)?
        .into_iter()
        .filter(|record| matches(&record.body));
    let record = eligible.next().ok_or_else(|| refuse(root,
        "archive no longer present and no durable exact reopen receipt exists; migration completeness is unknown"
    ))?;
    if eligible.next().is_some() {
        return Err(refuse(root, "durable reopen result is not unique"));
    }
    let body = &record.body;
    task_authorization::require_task_caller(
        root,
        wi,
        cockpit_protocol::REOPEN_ARCHIVED_WORK_ITEM_ACTION,
        runtime,
        Some(caller),
    )?;
    let sequence = body["sequence"]
        .as_u64()
        .filter(|value| *value != 0)
        .ok_or_else(|| refuse(root, "durable reopen receipt sequence is invalid"))?;
    let history = format!(".ai/work-items/archive-history/{wi}/{sequence}");
    if body["historyPath"] != history {
        return Err(refuse(
            root,
            "durable reopen receipt history path is invalid",
        ));
    }
    let admission_time = body["strictAuthorizationCheckedAt"]
        .as_str()
        .and_then(|value| DateTime::parse_from_rfc3339(value).ok())
        .ok_or_else(|| refuse(root, "durable reopen receipt has no exact admission time"))?;
    let key = |field: &Value| -> Result<Digest, ObserverError> {
        field
            .as_str()
            .and_then(|value| value.parse().ok())
            .ok_or_else(|| {
                refuse(
                    root,
                    "durable reopen receipt is missing exact approval binding",
                )
            })
    };
    let approved = task_authorization::recorded_archived_reopen_approval(
        root,
        wi,
        &key(&body["strictDecisionAuthorization"])?,
        input,
        admission_time,
    )?;
    let target_bound = task_authorization::recorded_archived_reopen_approval(
        root,
        wi,
        &key(&input["delegation"]["targetAuthorization"])?,
        &value(root, target)?,
        admission_time,
    )?;
    if target_bound.archive_manifest_digest != approved.archive_manifest_digest
        || target_bound.contract_digest != approved.contract_digest
        || target_bound.archive_evidence != approved.archive_evidence
        || input["archiveManifestDigest"] != json!(approved.archive_manifest_digest)
    {
        return Err(refuse(
            root,
            "durable reopen approvals do not bind the same original archive evidence",
        ));
    }
    let historical = |name: &str| {
        task_authorization::native_record_bytes(root, Path::new(&format!("{history}/{name}")))
    };
    let manifest = historical(&archive_name)?;
    if manifest != original_manifest(root, &target.archive_head, &original_path)? {
        return Err(refuse(
            root,
            "archived history no longer matches the approved committed manifest",
        ));
    }
    for (original, digest) in &approved.archive_evidence {
        let name = original
            .strip_prefix(&format!("{archive_prefix}/"))
            .filter(|name| name.starts_with(&format!("{wi}.")) && !name.contains(['/', '\\']))
            .ok_or_else(|| refuse(root, "durable approval has invalid archive evidence path"))?;
        if Digest::sha256_bytes(&historical(name)?) != *digest {
            return Err(refuse(
                root,
                "archived history no longer matches exact approval evidence",
            ));
        }
    }
    let retry = crate::load_recovery_decision(root, wi, Some(runtime))?;
    let expected_reason = format!(
        "Reopen archived Work Item after hosted_ci_failure: {}",
        input["reason"].as_str().unwrap_or_default()
    );
    let lifecycle = if let Some(retry) = &retry
        && retry.decision == "retry"
        && retry.evidence_refs == [record.path.clone()]
        && json!(retry.decided_at) == input["decidedAt"]
        && retry.reason == expected_reason
    {
        "checkpointed"
    } else {
        let active_prefix = ".ai/work-items/active";
        for suffix in ["contract.json", "summary.json"] {
            let path = format!("{active_prefix}/{wi}.{suffix}");
            let replaced = String::from_utf8(historical(&format!("{wi}.{suffix}"))?)
                .map_err(|error| refuse(root, error.to_string()))?
                .replace(
                    &format!("{archive_prefix}/{wi}"),
                    &format!("{active_prefix}/{wi}"),
                );
            if task_authorization::native_record_bytes(root, Path::new(&path))?
                != replaced.as_bytes()
            {
                return Err(refuse(
                    root,
                    "prior archive restore is recorded, but current retry completion cannot be proved",
                ));
            }
        }
        "restored_retry_pending"
    };
    Ok(Some(json!({
        "workItemId":wi, "state":"reopened", "sequence":sequence, "historyPath":history,
        "receiptPath":record.path, "receiptDigest":record.digest, "lifecycle":lifecycle,
        "replayed":true, "recovery": if lifecycle == "checkpointed" { json!(retry) } else { Value::Null },
        "nextAction": if lifecycle == "restored_retry_pending" {
            json!("Archive restore is recorded. Inspect the same Work Item and use its authorized retry action; do not reopen again.")
        } else { Value::Null },
    })))
}

pub(super) fn replay(
    root: &Path,
    wi: &str,
    target: &DelegatedReopenTargetIntent,
    input: &Value,
    runtime: &RuntimeContext,
    caller: &TaskAuthorizationCaller,
) -> Result<Option<Value>, ObserverError> {
    lifecycle_lock_guard::read_committed(root, wi, |root| {
        verify_frozen_checkout(root, input)?;
        let result = replay_read(root, wi, target, input, runtime, caller)?;
        verify_frozen_checkout(root, input)?;
        Ok(result)
    })
}
