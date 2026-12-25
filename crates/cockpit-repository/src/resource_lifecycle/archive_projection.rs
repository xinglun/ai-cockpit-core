use super::{
    Digest, ObserverError, Path, PostMergeSyncEvidence, canonical_expected_path,
    commit_tree_and_parents, finish_has_policy_bound_task_outcome_projection, fs, git_blob_bytes,
    git_common_dir, git_json, git_text, is_ancestor, local_archive_regular_json,
    materialize_git_revision, post_merge_sync_error, require_exact_parent_chain, single_parent,
    valid_git_object_id, validate_finish_attempt_history,
};

pub(super) fn validate_archive_stage_bytes(
    root: &Path,
    work_item_id: &str,
    finish_revision: &str,
    archive_revision: &str,
) -> Result<(), ObserverError> {
    validate_archive_stage_bytes_with_retry(
        root,
        work_item_id,
        finish_revision,
        archive_revision,
        false,
    )
}

fn validate_archive_stage_bytes_with_retry(
    root: &Path,
    work_item_id: &str,
    finish_revision: &str,
    archive_revision: &str,
    allow_local_retry: bool,
) -> Result<(), ObserverError> {
    let active = format!(".ai/work-items/active/{work_item_id}");
    let archive = format!(".ai/work-items/archive/{work_item_id}");
    let policy_bound_projection = finish_has_policy_bound_task_outcome_projection(
        root,
        work_item_id,
        finish_revision,
        allow_local_retry,
    )?;
    let source_report =
        git_blob_bytes(root, finish_revision, &format!("{active}.task-report.json"))?;
    let report_value: serde_json::Value =
        serde_json::from_slice(&source_report).map_err(|error| {
            post_merge_sync_error(
                root,
                format!("finish-stage Task Outcome report is invalid: {error}"),
            )
        })?;
    let cutoff_bound_report = report_value
        .get("usage")
        .is_some_and(|usage| !usage.is_null());
    let mut expected_artifacts = Vec::new();
    for suffix in [
        "contract.json",
        "summary.json",
        "task-report.json",
        "task-report.md",
        "events.jsonl",
    ] {
        let source = git_blob_bytes(root, finish_revision, &format!("{active}.{suffix}"))?;
        let expected =
            if cutoff_bound_report && matches!(suffix, "task-report.json" | "task-report.md") {
                source
            } else {
                crate::normalized_archive_artifact_bytes(suffix, &source, work_item_id)?
            };
        expected_artifacts.push((suffix, expected));
    }
    let finish_outcome = git_blob_bytes(root, finish_revision, &format!("{active}.outcome.json"))?;
    let mut outcome =
        crate::normalized_archive_artifact_bytes("outcome.json", &finish_outcome, work_item_id)?;
    let task_report_digest = expected_artifacts
        .iter()
        .find(|(suffix, _)| *suffix == "task-report.json")
        .map(|(_, bytes)| Digest::sha256_bytes(bytes).to_string());
    let task_report_markdown_digest = expected_artifacts
        .iter()
        .find(|(suffix, _)| *suffix == "task-report.md")
        .map(|(_, bytes)| Digest::sha256_bytes(bytes).to_string());
    let mut outcome_value: serde_json::Value =
        serde_json::from_slice(&outcome).map_err(|error| {
            post_merge_sync_error(
                root,
                format!("normalized archive Outcome is invalid: {error}"),
            )
        })?;
    if policy_bound_projection {
        let finish_outcome_value: serde_json::Value = serde_json::from_slice(&finish_outcome)
            .map_err(|error| {
                post_merge_sync_error(root, format!("finish-stage Outcome is invalid: {error}"))
            })?;
        if let Some(report) = finish_outcome_value.get("taskOutcomeReport") {
            outcome_value["taskOutcomeReport"] = report.clone();
        }
    }
    if let Some(digest) = task_report_digest {
        outcome_value["taskReportDigest"] = serde_json::json!(digest);
    }
    if let Some(digest) = task_report_markdown_digest {
        outcome_value["taskReportMarkdownDigest"] = serde_json::json!(digest);
    }
    outcome = serde_json::to_vec_pretty(&outcome_value).map_err(|error| {
        post_merge_sync_error(
            root,
            format!("normalized archive Outcome cannot be encoded: {error}"),
        )
    })?;
    expected_artifacts.push(("outcome.json", outcome));
    for (suffix, expected) in expected_artifacts {
        let actual = git_blob_bytes(root, archive_revision, &format!("{archive}.{suffix}"))?;
        if actual != expected {
            return Err(post_merge_sync_error(
                root,
                format!(
                    "archive-stage {suffix} bytes are not the exact normalized finish-stage artifact"
                ),
            ));
        }
    }
    Ok(())
}

pub(super) fn validate_current_archive_matches_revision(
    root: &Path,
    work_item_id: &str,
    archive_revision: &str,
) -> Result<(), ObserverError> {
    let prefix = format!(".ai/work-items/archive/{work_item_id}");
    for suffix in [
        "contract.json",
        "summary.json",
        "outcome.json",
        "task-report.json",
        "task-report.md",
        "events.jsonl",
        "archive.json",
    ] {
        let relative = format!("{prefix}.{suffix}");
        let path = root.join(&relative);
        let metadata = fs::symlink_metadata(&path).map_err(|source| ObserverError::Read {
            path: path.clone(),
            source,
        })?;
        if metadata.file_type().is_symlink() || !metadata.is_file() {
            return Err(post_merge_sync_error(
                root,
                format!("current archive artifact is not a regular file: {relative}"),
            ));
        }
        let current =
            crate::read_governance_bytes(&path).map_err(|source| ObserverError::Read {
                path: path.clone(),
                source,
            })?;
        let committed = git_blob_bytes(root, archive_revision, &relative)?;
        if current != committed {
            return Err(post_merge_sync_error(
                root,
                format!(
                    "current archive artifact differs from the selected immutable archive commit: {relative}"
                ),
            ));
        }
    }
    Ok(())
}

pub(super) fn archived_contract_digest_at_revision(
    root: &Path,
    work_item_id: &str,
    archive_revision: &str,
) -> Result<Digest, ObserverError> {
    let path = format!(".ai/work-items/archive/{work_item_id}.contract.json");
    let contract = git_json(root, archive_revision, &path)?;
    if contract["workItemId"] != serde_json::json!(work_item_id) {
        return Err(post_merge_sync_error(
            root,
            "selected archive Contract identifies a different Work Item",
        ));
    }
    crate::canonical_contract_digest(&contract).map_err(|error| {
        post_merge_sync_error(
            root,
            format!("selected archive Contract is invalid: {error}"),
        )
    })
}

pub(super) fn validate_documentation_projection(
    root: &Path,
    work_item_id: &str,
    archive_revision: &str,
    docs_revision: &str,
) -> Result<(), ObserverError> {
    let archive_digest =
        archived_contract_digest_at_revision(root, work_item_id, archive_revision)?;
    let short_id = work_item_id
        .split('-')
        .take(2)
        .collect::<Vec<_>>()
        .join("-");
    for suffix in ["", ".zh-CN", ".ja"] {
        let parity_path = format!("docs/reference/reference-parity{suffix}.md");
        let before = String::from_utf8(git_blob_bytes(root, archive_revision, &parity_path)?)
            .map_err(|error| {
                post_merge_sync_error(root, format!("parity source is not UTF-8: {error}"))
            })?;
        let after = String::from_utf8(git_blob_bytes(root, docs_revision, &parity_path)?).map_err(
            |error| post_merge_sync_error(root, format!("parity projection is not UTF-8: {error}")),
        )?;
        let (before_lines, before_row) = parity_row(root, work_item_id, &short_id, &before)?;
        let (after_lines, after_row) = parity_row(root, work_item_id, &short_id, &after)?;
        if before_lines != after_lines {
            return Err(post_merge_sync_error(
                root,
                "parity projection changed rows outside the target Work Item",
            ));
        }
        let old_cells = parity_cells(before_row);
        let new_cells = parity_cells(after_row);
        if old_cells.len() != 3
            || new_cells.len() != 3
            || old_cells[0] != new_cells[0]
            || old_cells[1] != new_cells[1]
            || !pending_status_projection(new_cells[1])
        {
            return Err(post_merge_sync_error(
                root,
                "parity projection must preserve the target Work Item's pending status",
            ));
        }
        let page_suffix = if suffix.is_empty() { "" } else { suffix };
        let source_evidence = old_cells[2];
        let evidence = new_cells[2];
        for required in [
            format!("[Work Item](../work-items/{work_item_id}{page_suffix}.md)"),
            format!(".ai/work-items/archive/{work_item_id}.contract.json"),
            format!(".ai/evidence/{work_item_id}.verification.json"),
            format!(".ai/work-items/archive/{work_item_id}.archive.json"),
            format!(".ai/decisions/{work_item_id}.close.json"),
            archive_digest.to_string(),
        ] {
            if !evidence.contains(&required) {
                return Err(post_merge_sync_error(
                    root,
                    format!("parity evidence cell is missing {required}"),
                ));
            }
        }
        if !evidence.contains(&format!(".ai/decisions/{work_item_id}.finalize")) {
            return Err(post_merge_sync_error(
                root,
                "parity evidence cell is missing the finalization receipt reference",
            ));
        }
        if !source_evidence.contains(&format!(
            ".ai/work-items/active/{work_item_id}.contract.json"
        )) || !source_evidence.contains(&format!(".ai/decisions/{work_item_id}.finalize"))
            || !source_evidence.contains(&format!(".ai/decisions/{work_item_id}.close.json"))
        {
            return Err(post_merge_sync_error(
                root,
                "parity source row does not describe the active-to-archive pending lifecycle",
            ));
        }
        if !pending_archive_evidence(evidence, work_item_id, suffix)
            || evidence.to_ascii_lowercase().contains("terminal")
            || evidence.to_ascii_lowercase().contains("implemented")
        {
            return Err(post_merge_sync_error(
                root,
                "parity evidence must record verification/archive and leave finalization/close pending",
            ));
        }

        let document_path = format!("docs/work-items/{work_item_id}{suffix}.md");
        let before = String::from_utf8(git_blob_bytes(root, archive_revision, &document_path)?)
            .map_err(|error| {
                post_merge_sync_error(root, format!("Work Item document is not UTF-8: {error}"))
            })?;
        let after = String::from_utf8(git_blob_bytes(root, docs_revision, &document_path)?)
            .map_err(|error| {
                post_merge_sync_error(
                    root,
                    format!("projected Work Item document is not UTF-8: {error}"),
                )
            })?;
        validate_work_item_document_projection(
            root,
            work_item_id,
            suffix,
            &archive_digest,
            &before,
            &after,
        )?;
    }
    Ok(())
}

fn pending_status_projection(status: &str) -> bool {
    let status = status.to_lowercase();
    status.contains("in progress") || status.contains("进行中") || status.contains("進行中")
}

fn pending_archive_evidence(evidence: &str, work_item_id: &str, suffix: &str) -> bool {
    let finalization = format!(".ai/decisions/{work_item_id}.finalize");
    let close = format!(".ai/decisions/{work_item_id}.close.json");
    let Some(finalization_at) = evidence.find(&finalization) else {
        return false;
    };
    let Some(close_at) = evidence.find(&close) else {
        return false;
    };
    if finalization_at >= close_at {
        return false;
    }
    let after_close = &evidence[close_at + close.len()..];
    if suffix == ".zh-CN" {
        evidence.contains("已通过")
            && evidence.contains("已记录")
            && after_close.contains("仍待完成")
    } else if suffix == ".ja" {
        evidence.contains("検証済み")
            && evidence.contains("記録済み")
            && after_close.contains("未完了")
    } else {
        let lower = evidence.to_ascii_lowercase();
        (lower.contains("is verified") || lower.contains("is passed"))
            && lower.contains("is recorded")
            && after_close.to_ascii_lowercase().contains("remain pending")
    }
}

fn parity_row<'a>(
    root: &Path,
    work_item_id: &str,
    short_id: &str,
    text: &'a str,
) -> Result<(Vec<&'a str>, &'a str), ObserverError> {
    let lines = text.split_inclusive('\n').collect::<Vec<_>>();
    let matches = |candidate: &str| {
        let cells = candidate
            .trim_end_matches('\n')
            .split('|')
            .collect::<Vec<_>>();
        let first = cells.get(1).map(|value| value.trim()).unwrap_or_default();
        first == work_item_id
            || first.starts_with(&format!("{work_item_id} "))
            || first.starts_with(&format!("{work_item_id}—"))
    };
    let mut target = lines
        .iter()
        .copied()
        .filter(|line| matches(line))
        .collect::<Vec<_>>();
    if target.is_empty() {
        target = lines
            .iter()
            .copied()
            .filter(|line| {
                let first = line
                    .trim_end_matches('\n')
                    .split('|')
                    .nth(1)
                    .unwrap_or_default()
                    .trim();
                first == short_id
                    || first.starts_with(&format!("{short_id} "))
                    || first.starts_with(&format!("{short_id}—"))
            })
            .collect();
    }
    if target.len() != 1 {
        return Err(post_merge_sync_error(
            root,
            "parity projection requires exactly one target row",
        ));
    }
    let row = target[0];
    Ok((lines.into_iter().filter(|line| *line != row).collect(), row))
}

fn parity_cells(row: &str) -> Vec<&str> {
    let raw = row.trim_end_matches('\n').split('|').collect::<Vec<_>>();
    raw.iter()
        .skip(1)
        .take(raw.len().saturating_sub(2))
        .map(|cell| cell.trim())
        .collect()
}

pub(super) fn validate_work_item_document_projection(
    root: &Path,
    work_item_id: &str,
    suffix: &str,
    archive_digest: &Digest,
    before: &str,
    after: &str,
) -> Result<(), ObserverError> {
    let (before_header, before_body) = markdown_frontmatter(before).ok_or_else(|| {
        post_merge_sync_error(root, "archived Work Item page has invalid frontmatter")
    })?;
    let (after_header, after_body) = markdown_frontmatter(after).ok_or_else(|| {
        post_merge_sync_error(root, "promoted Work Item page has invalid frontmatter")
    })?;
    if unprojected_frontmatter_lines(before_header) != unprojected_frontmatter_lines(after_header) {
        return Err(post_merge_sync_error(
            root,
            "Work Item promotion changed unrelated frontmatter",
        ));
    }
    let has_terminal_field = |header: &str| {
        header.lines().any(|line| {
            line.split_once(": ")
                .is_some_and(|(key, _)| key.starts_with("terminal"))
        })
    };
    let old_digest = unique_frontmatter_field(before_header, "contractDigest");
    let new_digest = unique_frontmatter_field(after_header, "contractDigest");
    if unique_frontmatter_field(before_header, "status") != Some("in_progress")
        || unique_frontmatter_field(after_header, "status") != Some("in_progress")
        || unique_frontmatter_field(before_header, "workItemId") != Some(work_item_id)
        || unique_frontmatter_field(after_header, "workItemId") != Some(work_item_id)
        || old_digest
            .and_then(|value| value.parse::<Digest>().ok())
            .is_none()
        || new_digest != Some(archive_digest.to_string().as_str())
        || has_terminal_field(before_header)
        || has_terminal_field(after_header)
    {
        return Err(post_merge_sync_error(
            root,
            "Work Item document must remain pending and bind the archived Contract digest without terminal fields",
        ));
    }
    let old_digest = old_digest.expect("the Contract digest was validated above");
    let old_target = format!("../../.ai/work-items/active/{work_item_id}.contract.json");
    let new_target = format!("../../.ai/work-items/archive/{work_item_id}.contract.json");
    if before_body.matches(&old_target).count() != 1 {
        return Err(post_merge_sync_error(
            root,
            "archived Work Item page must contain exactly one active Contract link before projection",
        ));
    }
    let mut expected_body = before_body.replace(&old_target, &new_target);
    let (old_label, new_label) = match suffix {
        ".zh-CN" => ("当前 [", "已归档的 ["),
        ".ja" => (" active な [", "アーカイブ済みの ["),
        _ => ("active [", "archived ["),
    };
    if expected_body.matches(old_label).count() != 1 {
        return Err(post_merge_sync_error(
            root,
            "Work Item page Contract link label is not the expected active projection",
        ));
    }
    expected_body = expected_body.replacen(old_label, new_label, 1);
    expected_body = expected_body.replace(old_digest, &archive_digest.to_string());
    if expected_body != after_body {
        return Err(post_merge_sync_error(
            root,
            "Work Item page body changed beyond the Contract path and digest projection",
        ));
    }
    Ok(())
}

fn unique_frontmatter_field<'a>(header: &'a str, key: &str) -> Option<&'a str> {
    let mut matches = header
        .lines()
        .filter_map(|line| line.split_once(": "))
        .filter(|(candidate, _)| *candidate == key)
        .map(|(_, value)| value);
    let value = matches.next()?;
    matches.next().is_none().then_some(value)
}

fn markdown_frontmatter(text: &str) -> Option<(&str, &str)> {
    if !text.starts_with("---\n") {
        return None;
    }
    let end = text[4..].find("\n---\n")? + 4;
    Some((&text[4..end], &text[end..]))
}

fn unprojected_frontmatter_lines(header: &str) -> Vec<String> {
    let projected = ["contractDigest"];
    header
        .lines()
        .filter(|line| {
            !projected.iter().any(|key| {
                line.strip_prefix(key)
                    .is_some_and(|tail| tail.starts_with(':'))
            })
        })
        .map(str::to_owned)
        .collect()
}

pub(super) fn validate_post_merge_sync_commit_stages(
    root: &Path,
    work_item_id: &str,
    sync: &PostMergeSyncEvidence,
) -> Result<(), ObserverError> {
    let source = &sync.source_pull_request;
    let followup = &sync.sync_pull_request;
    let source_merge = source
        .merge_commit
        .as_deref()
        .ok_or_else(|| post_merge_sync_error(root, "source PR merge commit is missing"))?;
    let sync_merge = followup
        .merge_commit
        .as_deref()
        .ok_or_else(|| post_merge_sync_error(root, "sync PR merge commit is missing"))?;
    require_exact_parent_chain(
        root,
        source_merge,
        &[&source.base_revision, &source.head_revision],
    )?;
    require_exact_parent_chain(root, sync_merge, &[source_merge, &followup.head_revision])?;
    let (source_merge_tree, _) = commit_tree_and_parents(root, source_merge)?;
    let (source_head_tree, _) = commit_tree_and_parents(root, &source.head_revision)?;
    let (sync_merge_tree, _) = commit_tree_and_parents(root, sync_merge)?;
    let (sync_head_tree, _) = commit_tree_and_parents(root, &followup.head_revision)?;
    if source_merge_tree != source_head_tree || sync_merge_tree != sync_head_tree {
        return Err(post_merge_sync_error(
            root,
            "the reviewed merge trees differ from their exact PR head trees",
        ));
    }
    let common = git_text(root, &["merge-base", source_merge, &followup.head_revision])
        .ok_or_else(|| post_merge_sync_error(root, "cannot determine source/sync merge base"))?;
    if common != source.head_revision || is_ancestor(root, source_merge, &followup.head_revision)? {
        return Err(post_merge_sync_error(
            root,
            "source merge must remain separate from the sync PR head, with the source PR head as their merge base",
        ));
    }
    if !is_ancestor(root, &source.head_revision, &sync.finish_revision)?
        || !is_ancestor(root, &sync.finish_revision, &sync.archive_revision)?
        || !is_ancestor(root, &sync.archive_revision, &sync.docs_revision)?
        || !is_ancestor(root, &sync.docs_revision, sync_merge)?
    {
        return Err(post_merge_sync_error(
            root,
            "finish, archive, docs, and sync merge do not form the required ancestry",
        ));
    }
    require_exact_parent_chain(root, &sync.archive_revision, &[&sync.finish_revision])?;
    require_exact_parent_chain(root, &sync.docs_revision, &[&sync.archive_revision])?;
    validate_finish_attempt_history(
        root,
        work_item_id,
        &source.head_revision,
        &sync.finish_revision,
        sync_merge,
    )?;

    let active_prefix = format!(".ai/work-items/active/{work_item_id}");
    let archive_prefix = format!(".ai/work-items/archive/{work_item_id}");
    let (_, finish_parents) = commit_tree_and_parents(root, &sync.finish_revision)?;
    let finish_parent = finish_parents
        .first()
        .ok_or_else(|| post_merge_sync_error(root, "finish stage has no first-parent revision"))?;
    let finish_operation = |path: &str| {
        let spec = format!("{finish_parent}:{path}");
        let operation = if git_text(root, &["rev-parse", "--verify", &spec]).is_some() {
            "M"
        } else {
            "A"
        };
        format!("{operation}:{path}")
    };
    let expected_finish = [
        finish_operation(&format!(".ai/evidence/{work_item_id}.verification.json")),
        finish_operation(&format!("{active_prefix}.events.jsonl")),
        finish_operation(&format!("{active_prefix}.outcome.json")),
        format!("M:{active_prefix}.summary.json"),
        finish_operation(&format!("{active_prefix}.task-report.json")),
        finish_operation(&format!("{active_prefix}.task-report.md")),
    ];
    let expected_archive = archive_stage_path_changes(&active_prefix, &archive_prefix);
    let expected_docs = [
        "M:docs/reference/reference-parity.ja.md".to_owned(),
        "M:docs/reference/reference-parity.md".to_owned(),
        "M:docs/reference/reference-parity.zh-CN.md".to_owned(),
        format!("M:docs/work-items/{work_item_id}.ja.md"),
        format!("M:docs/work-items/{work_item_id}.md"),
        format!("M:docs/work-items/{work_item_id}.zh-CN.md"),
    ];
    validate_stage_changes(root, &sync.finish_revision, &expected_finish)?;
    validate_stage_changes(root, &sync.archive_revision, &expected_archive)?;
    validate_stage_changes(root, &sync.docs_revision, &expected_docs)?;
    validate_archive_stage_bytes(
        root,
        work_item_id,
        &sync.finish_revision,
        &sync.archive_revision,
    )?;
    validate_current_archive_matches_revision(root, work_item_id, &sync.archive_revision)?;
    validate_documentation_projection(
        root,
        work_item_id,
        &sync.archive_revision,
        &sync.docs_revision,
    )?;

    let verification_path = format!(".ai/evidence/{work_item_id}.verification.json");
    require_same_git_blob(root, &sync.finish_revision, sync_merge, &verification_path)?;
    let verification = git_json(root, &sync.finish_revision, &verification_path)?;
    if verification["passed"] != serde_json::json!(true) {
        return Err(post_merge_sync_error(
            root,
            "the immutable finish-stage verification evidence is not passed",
        ));
    }
    let archived_runtime_digest: Digest = serde_json::from_value(
        verification["receipt"]["runtimeDigest"].clone(),
    )
    .map_err(|error| {
        post_merge_sync_error(
            root,
            format!("finish-stage verification Runtime digest is invalid: {error}"),
        )
    })?;
    let archived_runtime_version = verification["receipt"]["runtimeVersion"]
        .as_str()
        .ok_or_else(|| post_merge_sync_error(root, "finish-stage Runtime version is missing"))?;
    let archive_manifest_path = format!("{archive_prefix}.archive.json");
    require_same_git_blob(
        root,
        &sync.archive_revision,
        sync_merge,
        &archive_manifest_path,
    )?;
    let archive_manifest = git_json(root, &sync.archive_revision, &archive_manifest_path)?;
    let manifest_runtime_digest: Digest =
        serde_json::from_value(archive_manifest["runtimeDigest"].clone()).map_err(|error| {
            post_merge_sync_error(
                root,
                format!("archive manifest Runtime digest is invalid: {error}"),
            )
        })?;
    if manifest_runtime_digest != archived_runtime_digest
        || archive_manifest["runtimeVersion"].as_str() != Some(archived_runtime_version)
    {
        return Err(post_merge_sync_error(
            root,
            "archive manifest does not preserve the finish-stage Runtime identity",
        ));
    }
    let historical_checkout = materialize_git_revision(root, &sync.archive_revision)?;
    crate::verify_archive_manifest(
        &historical_checkout.repository,
        work_item_id,
        &archive_manifest,
    )?;
    for name in [
        "contract.json",
        "events.jsonl",
        "outcome.json",
        "summary.json",
        "task-report.json",
        "task-report.md",
    ] {
        let path = format!("{archive_prefix}.{name}");
        require_same_git_blob(root, &sync.archive_revision, sync_merge, &path)?;
    }
    let main_ref = format!(
        "refs/remotes/{}/{}",
        followup.base_remote, followup.base_branch
    );
    let remote_main = git_text(root, &["rev-parse", "--verify", &main_ref]).ok_or_else(|| {
        post_merge_sync_error(
            root,
            format!("cannot resolve synced default branch {main_ref}"),
        )
    })?;
    if !is_ancestor(root, &sync.current_main_revision, &remote_main)? {
        return Err(post_merge_sync_error(
            root,
            "the remote-tracking default branch no longer contains the reviewed sync merge",
        ));
    }
    let common_dir = git_common_dir(root)?;
    if common_dir != canonical_expected_path(&sync.git_common_dir)? {
        return Err(post_merge_sync_error(
            root,
            "post-merge sync evidence is bound to a different Git common directory",
        ));
    }
    Ok(())
}

pub(super) fn archive_stage_path_changes(active: &str, archive: &str) -> Vec<String> {
    let mut changes = vec![format!("A:{archive}.archive.json")];
    for suffix in [
        "contract.json",
        "summary.json",
        "events.jsonl",
        "outcome.json",
        "task-report.json",
        "task-report.md",
    ] {
        changes.push(format!("D:{active}.{suffix}"));
        changes.push(format!("A:{archive}.{suffix}"));
    }
    changes
}

pub fn validate_release_archive_git_binding(
    root: &Path,
    work_item_id: &str,
    finish: &str,
    archive: &str,
    finish_parent: &str,
) -> Result<(), ObserverError> {
    if !work_item_id.strip_prefix("WI-").is_some_and(|suffix| {
        suffix
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric)
            && suffix
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
    }) {
        return Err(post_merge_sync_error(
            root,
            "invalid archive Work Item identity",
        ));
    }
    if !root.is_absolute()
        || ![finish, archive, finish_parent]
            .into_iter()
            .all(valid_git_object_id)
    {
        return Err(post_merge_sync_error(
            root,
            "archive Git binding requires an absolute repository path and full commit IDs",
        ));
    }
    if git_text(root, &["rev-parse", "HEAD"]).as_deref() != Some(archive) {
        return Err(post_merge_sync_error(
            root,
            "checkout does not match the archive commit",
        ));
    }
    if git_text(
        root,
        &["rev-parse", "--verify", &format!("{finish}^{{commit}}")],
    )
    .as_deref()
        != Some(finish)
    {
        return Err(post_merge_sync_error(
            root,
            "finish revision is not a local commit",
        ));
    }
    require_exact_parent_chain(root, finish, &[finish_parent])?;
    if !is_ancestor(root, finish, archive)? {
        return Err(post_merge_sync_error(
            root,
            "archive does not descend from the finish commit",
        ));
    }
    let expected = archive_stage_path_changes(
        &format!(".ai/work-items/active/{work_item_id}"),
        &format!(".ai/work-items/archive/{work_item_id}"),
    );
    validate_commit_path_changes(root, finish, archive, &expected)
}

pub fn validate_local_archive_transition(
    root: &Path,
    work_item_id: &str,
    finish: &str,
    archive_revision: &str,
) -> Result<(), ObserverError> {
    crate::validate_work_item_id(work_item_id)?;
    validate_archive_transition(root, work_item_id, finish, archive_revision, None)
}

pub struct ReleaseArchiveProviderEvidence<'a> {
    pub repository: &'a str,
    pub pull_request_json: &'a [u8],
    pub default_head: &'a str,
}

pub fn validate_release_archive_transition(
    root: &Path,
    work_item_id: &str,
    finish: &str,
    archive_revision: &str,
    provider: Option<ReleaseArchiveProviderEvidence<'_>>,
) -> Result<(), ObserverError> {
    let valid_id = work_item_id.strip_prefix("WI-").is_some_and(|suffix| {
        suffix
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric)
            && suffix
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
    });
    if !valid_id {
        return Err(post_merge_sync_error(root, "invalid work item identity"));
    }
    if [finish, archive_revision]
        .into_iter()
        .any(|revision| revision.len() != 40 || !valid_git_object_id(revision))
    {
        return Err(post_merge_sync_error(
            root,
            "revisions must be full commit identities",
        ));
    }
    validate_archive_transition(root, work_item_id, finish, archive_revision, provider)
}

fn validate_archive_provider_evidence(
    root: &Path,
    finish: &str,
    archive_revision: &str,
    contract: &serde_json::Value,
    provider: ReleaseArchiveProviderEvidence<'_>,
) -> Result<(), ObserverError> {
    let valid_component = |value: &str| {
        !value.is_empty()
            && value
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
    };
    if !provider
        .repository
        .split_once('/')
        .is_some_and(|(owner, repository)| valid_component(owner) && valid_component(repository))
    {
        return Err(post_merge_sync_error(root, "invalid provider repository"));
    }
    if provider.default_head.len() != 40 || !valid_git_object_id(provider.default_head) {
        return Err(post_merge_sync_error(
            root,
            "invalid provider default branch head",
        ));
    }
    crate::reject_duplicate_json_keys(provider.pull_request_json).map_err(|error| {
        post_merge_sync_error(root, format!("invalid provider PR response: {error}"))
    })?;
    let pr: serde_json::Value =
        serde_json::from_slice(provider.pull_request_json).map_err(|error| {
            post_merge_sync_error(root, format!("invalid provider PR response: {error}"))
        })?;
    let identity_error = || post_merge_sync_error(root, "provider identity mismatch");
    let number = pr["number"]
        .as_u64()
        .filter(|number| *number > 0)
        .ok_or_else(identity_error)?;
    let expected_url = format!("https://github.com/{}/pull/{number}", provider.repository);
    let context = &contract["resourceContext"];
    let historical_base = context["baseBranch"]
        .as_str()
        .filter(|value| !value.is_empty())
        .ok_or_else(identity_error)?;
    let head = &pr["head"];
    let base = &pr["base"];
    let pr_head = head["sha"]
        .as_str()
        .filter(|revision| revision.len() == 40 && valid_git_object_id(revision))
        .ok_or_else(identity_error)?;
    if pr["html_url"] != expected_url
        || context["pullRequest"] != expected_url
        || context["provider"] != "github"
        || context["branch"] != head["ref"]
        || pr["state"] != "closed"
        || pr["merged"] != true
        || pr["merge_commit_sha"] != archive_revision
        || base["ref"] != historical_base
        || base["repo"]["full_name"] != provider.repository
        || head["repo"]["full_name"] != provider.repository
    {
        return Err(identity_error());
    }
    if !is_ancestor(root, finish, pr_head)?
        || !is_ancestor(root, pr_head, archive_revision)?
        || commit_tree_and_parents(root, pr_head)?.0
            != commit_tree_and_parents(root, archive_revision)?.0
        || !is_ancestor(root, archive_revision, provider.default_head)?
    {
        return Err(post_merge_sync_error(
            root,
            "provider PR and default branch do not bind the source and archived merge tree",
        ));
    }
    Ok(())
}

fn validate_archive_transition(
    root: &Path,
    work_item_id: &str,
    finish: &str,
    archive_revision: &str,
    provider: Option<ReleaseArchiveProviderEvidence<'_>>,
) -> Result<(), ObserverError> {
    for revision in [finish, archive_revision] {
        if !valid_git_object_id(revision)
            || git_text(
                root,
                &["rev-parse", "--verify", &format!("{revision}^{{commit}}")],
            )
            .as_deref()
                != Some(revision)
        {
            return Err(post_merge_sync_error(
                root,
                "archive transition requires full local commit IDs",
            ));
        }
    }
    single_parent(root, finish)?;
    if !is_ancestor(root, finish, archive_revision)? {
        return Err(post_merge_sync_error(
            root,
            "archive does not descend from the finish commit",
        ));
    }

    let active = format!(".ai/work-items/active/{work_item_id}");
    let archive = format!(".ai/work-items/archive/{work_item_id}");
    validate_commit_path_changes(
        root,
        finish,
        archive_revision,
        &archive_stage_path_changes(&active, &archive),
    )?;
    let contract = git_json(root, finish, &format!("{active}.contract.json"))?;
    let repository = local_archive_regular_json(root, finish, ".ai/agent-interface.json")?;
    let repository_id = repository["repositoryId"]
        .as_str()
        .filter(|id| !id.is_empty());
    if repository_id.is_none()
        || contract["repositoryId"].as_str() != repository_id
        || contract["workItemId"] != work_item_id
        || contract["state"] != "implementation_active"
    {
        return Err(post_merge_sync_error(
            root,
            "source Contract identity or state mismatch",
        ));
    }
    if let Some(provider) = provider {
        validate_archive_provider_evidence(root, finish, archive_revision, &contract, provider)?;
    }
    let manifest = git_json(root, archive_revision, &format!("{archive}.archive.json"))?;
    if manifest["state"] != "archived" || manifest["workItemId"] != work_item_id {
        return Err(post_merge_sync_error(root, "archive identity mismatch"));
    }
    for (field, suffix) in [
        ("contract", "contract.json"),
        ("summary", "summary.json"),
        ("events", "events.jsonl"),
        ("outcome", "outcome.json"),
        ("taskReport", "task-report.json"),
        ("taskReportMarkdown", "task-report.md"),
    ] {
        let path = format!("{archive}.{suffix}");
        let bytes = git_blob_bytes(root, archive_revision, &path)?;
        if manifest["files"][format!("{field}Path")] != path
            || manifest["files"][format!("{field}Digest")]
                != Digest::sha256_bytes(&bytes).to_string()
        {
            return Err(post_merge_sync_error(
                root,
                format!("archive artifact binding mismatch: {path}"),
            ));
        }
    }
    let summary = git_json(root, finish, &format!("{active}.summary.json"))?;
    let outcome = git_json(root, finish, &format!("{active}.outcome.json"))?;
    if summary["taskOutcomeProjectionPolicy"].is_object()
        || summary["lifecycleFacts"]["taskOutcomeProjectionFinishBinding"].is_object()
        || outcome.get("taskOutcomeReport").is_some()
    {
        let report = git_json(root, finish, &format!("{active}.task-report.json"))?;
        if outcome["taskOutcomeReport"] != report
            || summary["taskOutcomeProjectionPolicy"]["repositoryId"].as_str() != repository_id
        {
            return Err(post_merge_sync_error(
                root,
                "source Outcome projection policy is not bound",
            ));
        }
    }
    validate_archive_stage_bytes_with_retry(root, work_item_id, finish, archive_revision, true)
}

pub(super) fn validate_stage_changes(
    root: &Path,
    revision: &str,
    expected: &[String],
) -> Result<(), ObserverError> {
    let (_, parents) = commit_tree_and_parents(root, revision)?;
    if parents.len() != 1 {
        return Err(post_merge_sync_error(
            root,
            format!("stage commit must have exactly one parent: {revision}"),
        ));
    }
    validate_commit_path_changes(root, &parents[0], revision, expected)
}

pub(super) fn validate_commit_path_changes(
    root: &Path,
    base_revision: &str,
    revision: &str,
    expected: &[String],
) -> Result<(), ObserverError> {
    let changes = git_text(
        root,
        &[
            "diff-tree",
            "--raw",
            "--no-commit-id",
            "-r",
            "--no-renames",
            base_revision,
            revision,
        ],
    )
    .ok_or_else(|| {
        post_merge_sync_error(root, format!("cannot inspect stage commit {revision}"))
    })?;
    let mut actual = Vec::new();
    for line in changes.lines() {
        let (metadata, paths) = line.split_once('\t').ok_or_else(|| {
            post_merge_sync_error(root, format!("malformed Git diff record for {revision}"))
        })?;
        let fields = metadata.split_whitespace().collect::<Vec<_>>();
        if fields.len() != 5 || !fields[0].starts_with(':') {
            return Err(post_merge_sync_error(
                root,
                format!("malformed Git diff metadata for {revision}"),
            ));
        }
        let old_mode = fields[0].trim_start_matches(':');
        let new_mode = fields[1];
        let status = fields[4];
        if !matches!(old_mode, "000000" | "100644") || !matches!(new_mode, "000000" | "100644") {
            return Err(post_merge_sync_error(
                root,
                format!("stage commit changes an unexpected file mode: {revision}"),
            ));
        }
        let operation = match status.as_bytes().first().copied() {
            Some(b'M') if old_mode == "100644" && new_mode == "100644" => {
                format!("M:{paths}")
            }
            Some(b'A') if old_mode == "000000" && new_mode == "100644" => {
                format!("A:{paths}")
            }
            Some(b'D') if old_mode == "100644" && new_mode == "000000" => {
                format!("D:{paths}")
            }
            _ => {
                return Err(post_merge_sync_error(
                    root,
                    format!("stage commit contains an unapproved path operation: {revision}"),
                ));
            }
        };
        actual.push(operation);
    }
    actual.sort();
    let mut expected = expected.to_vec();
    expected.sort();
    if actual != expected {
        return Err(post_merge_sync_error(
            root,
            format!("stage commit changed paths outside its exact approved set: {revision}"),
        ));
    }
    Ok(())
}

pub(super) fn require_same_git_blob(
    root: &Path,
    left_revision: &str,
    right_revision: &str,
    path: &str,
) -> Result<(), ObserverError> {
    let left_spec = format!("{left_revision}:{path}");
    let right_spec = format!("{right_revision}:{path}");
    let left = git_text(root, &["rev-parse", "--verify", &left_spec]).ok_or_else(|| {
        post_merge_sync_error(
            root,
            format!("required historical blob is missing: {left_spec}"),
        )
    })?;
    let right = git_text(root, &["rev-parse", "--verify", &right_spec]).ok_or_else(|| {
        post_merge_sync_error(
            root,
            format!("required final blob is missing: {right_spec}"),
        )
    })?;
    if left != right {
        return Err(post_merge_sync_error(
            root,
            format!("immutable historical blob changed after its stage: {path}"),
        ));
    }
    Ok(())
}
