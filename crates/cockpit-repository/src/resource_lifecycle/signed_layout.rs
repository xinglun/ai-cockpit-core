use super::{
    BTreeSet, Command, Contract, Digest, FinishAttemptBindings, MAX_EXTERNAL_EVIDENCE_BYTES,
    ObserverError, Path, PostMergeSyncEvidence, ResourceFinalizationContext,
    ResourceFinalizationReceipt, RuntimeContext, SummaryState, archive_stage_path_changes,
    atomic_json, commit_tree_and_parents, finish_attempt_bindings, finish_attempt_matches,
    finish_checkpoint_matches, finish_checkpoint_matches_kind, fs, git_blob_bytes, git_json,
    git_text, is_ancestor, materialize_git_revision, post_merge_sync_error, read_contract,
    read_json, repository_id, require_exact_parent_chain, require_same_git_blob,
    valid_git_object_id, validate_archive_stage_bytes, validate_current_archive_matches_revision,
    validate_documentation_projection, validate_finish_checkpoint_parent,
    validate_post_merge_sync_commit_stages, validate_post_merge_sync_delegated_evidence,
    validate_post_merge_sync_local_state, validate_stage_changes,
};

#[cfg(test)]
pub(super) fn validate_post_merge_layout_stages(
    root: &Path,
    id: &str,
    sync: &PostMergeSyncEvidence,
) -> Result<(), ObserverError> {
    validate_post_merge_layout_stages_for_schema(
        root,
        id,
        sync,
        cockpit_protocol::RESOURCE_FINALIZATION_LIFECYCLE_LAYOUT_SCHEMA_VERSION,
    )
}

pub(super) fn validate_post_merge_layout_stages_for_schema(
    root: &Path,
    id: &str,
    sync: &PostMergeSyncEvidence,
    schema_version: u32,
) -> Result<(), ObserverError> {
    use cockpit_protocol::{PostMergeDocumentation as Docs, PostMergeLifecycleLayout as Layout};
    let source = &sync.source_pull_request;
    let followup = &sync.sync_pull_request;
    let m0 = source
        .merge_commit
        .as_deref()
        .ok_or_else(|| post_merge_sync_error(root, "missing source merge"))?;
    let m1 = followup
        .merge_commit
        .as_deref()
        .ok_or_else(|| post_merge_sync_error(root, "missing sync merge"))?;
    prove_clean_merge(root, &source.base_revision, &source.head_revision, m0)?;
    if !is_ancestor(root, m0, &followup.base_revision)? {
        return Err(post_merge_sync_error(
            root,
            "actual sync base does not contain the source merge",
        ));
    }
    let (_, m1_parents) = commit_tree_and_parents(root, m1)?;
    if m1_parents.len() != 2 {
        return Err(post_merge_sync_error(
            root,
            "sync merge commit must have exactly two parents",
        ));
    }
    let actual_base = &m1_parents[0];
    if m1_parents[1] != followup.head_revision {
        return Err(post_merge_sync_error(
            root,
            "actual sync merge second parent does not match the reviewed PR head",
        ));
    }
    if !is_ancestor(root, &followup.base_revision, actual_base)? {
        return Err(post_merge_sync_error(
            root,
            "provider-reported sync base is not an ancestor of the actual merge first parent",
        ));
    }
    if git_text(root, &["merge-base", actual_base, &followup.head_revision]).as_deref()
        != Some(source.head_revision.as_str())
    {
        return Err(post_merge_sync_error(
            root,
            "actual sync base must preserve the original source-head fork",
        ));
    }
    prove_clean_merge(root, actual_base, &followup.head_revision, m1)?;
    if git_text(
        root,
        &[
            "merge-base",
            &followup.base_revision,
            &followup.head_revision,
        ],
    )
    .as_deref()
        != Some(source.head_revision.as_str())
        || is_ancestor(root, m0, &followup.head_revision)?
    {
        return Err(post_merge_sync_error(
            root,
            "sync branch must preserve the original source-head fork",
        ));
    }
    let combined = sync.lifecycle_layout == Some(Layout::Combined);
    let finish_parent = single_parent(root, &sync.finish_revision)?;
    let signed_dispatch = validate_layout_attempt_history(
        root,
        id,
        &source.head_revision,
        &finish_parent,
        &sync.finish_revision,
        m1,
        schema_version
            == cockpit_protocol::RESOURCE_FINALIZATION_EVIDENCE_OBSERVATION_SCHEMA_VERSION,
    )?;
    let active = format!(".ai/work-items/active/{id}");
    let archive = format!(".ai/work-items/archive/{id}");
    require_same_git_blob_at(
        root,
        &source.head_revision,
        &format!("{active}.contract.json"),
        &sync.archive_revision,
        &format!("{archive}.contract.json"),
    )?;
    let artifacts = [
        "contract.json",
        "summary.json",
        "outcome.json",
        "events.jsonl",
        "task-report.json",
        "task-report.md",
    ];
    let final_prefix = if combined { &archive } else { &active };
    let mut lifecycle_changes = Vec::new();
    for suffix in artifacts {
        let old = format!("{active}.{suffix}");
        let new = format!("{final_prefix}.{suffix}");
        if combined {
            if git_path_exists(root, &finish_parent, &format!("{archive}.{suffix}")) {
                return Err(post_merge_sync_error(
                    root,
                    "combined lifecycle cannot overwrite an existing archive",
                ));
            }
            if git_path_exists(root, &finish_parent, &old) {
                lifecycle_changes.push(format!("D:{old}"));
            }
            lifecycle_changes.push(format!("A:{new}"));
        } else if suffix != "contract.json" {
            lifecycle_changes.push(format!(
                "{}:{new}",
                if git_path_exists(root, &finish_parent, &old) {
                    "M"
                } else {
                    "A"
                }
            ));
        }
    }
    if combined {
        let path = format!("{archive}.archive.json");
        if git_path_exists(root, &finish_parent, &path) {
            return Err(post_merge_sync_error(
                root,
                "archive manifest already exists",
            ));
        }
        lifecycle_changes.push(format!("A:{path}"));
    }
    let verification_path = format!(".ai/evidence/{id}.verification.json");
    let (verification_changed, predecessor_verification_exists) =
        if let Some(validated) = &signed_dispatch {
            (
                validated.predecessor_verification_oid.as_deref()
                    != Some(validated.evidence.oid.as_str()),
                validated.predecessor_verification_oid.is_some(),
            )
        } else {
            (
                git_blob_bytes(root, &finish_parent, &verification_path).ok()
                    != git_blob_bytes(root, &sync.finish_revision, &verification_path).ok(),
                git_path_exists(root, &finish_parent, &verification_path),
            )
        };
    if verification_changed {
        lifecycle_changes.push(format!(
            "{}:{verification_path}",
            if predecessor_verification_exists {
                "M"
            } else {
                "A"
            }
        ));
    }
    for path in layout_new_attempt_paths(root, id, &source.head_revision, &sync.finish_revision)? {
        if !git_path_exists(root, &finish_parent, &path) {
            lifecycle_changes.push(format!("A:{path}"));
        }
    }
    if let Some(validated) = &signed_dispatch {
        lifecycle_changes.push(format!("A:{}", validated.dispatch_path));
    }
    validate_stage_changes(root, &sync.finish_revision, &lifecycle_changes)?;
    validate_layout_finish_semantics_with_replay(
        root,
        id,
        &finish_parent,
        &sync.finish_revision,
        &sync.archive_revision,
        combined,
        signed_dispatch,
    )?;
    if !combined {
        require_exact_parent_chain(root, &sync.archive_revision, &[&sync.finish_revision])?;
        let archive_changes = archive_stage_path_changes(&active, &archive);
        validate_stage_changes(root, &sync.archive_revision, &archive_changes)?;
        validate_archive_stage_bytes(root, id, &sync.finish_revision, &sync.archive_revision)?;
    }
    match sync.documentation {
        Some(Docs::Projected) => {
            require_exact_parent_chain(root, &sync.docs_revision, &[&sync.archive_revision])?;
            let expected = [
                "M:docs/reference/reference-parity.md".to_owned(),
                "M:docs/reference/reference-parity.zh-CN.md".to_owned(),
                "M:docs/reference/reference-parity.ja.md".to_owned(),
                format!("M:docs/work-items/{id}.md"),
                format!("M:docs/work-items/{id}.zh-CN.md"),
                format!("M:docs/work-items/{id}.ja.md"),
            ];
            validate_stage_changes(root, &sync.docs_revision, &expected)?;
            validate_documentation_projection(
                root,
                id,
                &sync.archive_revision,
                &sync.docs_revision,
            )?;
            for path in expected.iter().map(|entry| &entry[2..]) {
                require_same_git_blob(root, &sync.docs_revision, m1, path)?;
            }
        }
        Some(Docs::Absent) => {
            let contract = git_json(
                root,
                &source.head_revision,
                &format!("{active}.contract.json"),
            )?;
            if !contract["documentationImpact"].is_null()
                || contract["scope"].as_array().is_some_and(|paths| {
                    paths.iter().any(|p| {
                        p.as_str().is_some_and(|p| {
                            p.starts_with("docs/work-items/") || p.contains("reference-parity")
                        })
                    })
                })
            {
                return Err(post_merge_sync_error(
                    root,
                    "Contract declares documentation obligations incompatible with absent projection",
                ));
            }
            for rev in [
                &source.head_revision,
                &finish_parent,
                &sync.archive_revision,
                &followup.base_revision,
                &followup.head_revision,
                actual_base,
                &m1.to_owned(),
            ] {
                validate_absent_projection(root, id, rev)?;
            }
        }
        None => {
            return Err(post_merge_sync_error(
                root,
                "documentation mode is required",
            ));
        }
    }
    if sync.docs_revision != followup.head_revision {
        return Err(post_merge_sync_error(
            root,
            "sync head differs from the final lifecycle/documentation revision",
        ));
    }
    validate_current_archive_matches_revision(root, id, &sync.archive_revision)?;
    let archive_checkout = materialize_git_revision(root, &sync.archive_revision)?;
    let manifest = git_json(
        root,
        &sync.archive_revision,
        &format!("{archive}.archive.json"),
    )?;
    crate::verify_archive_manifest(&archive_checkout.repository, id, &manifest)?;
    for suffix in artifacts.into_iter().chain(["archive.json"]) {
        require_same_git_blob(
            root,
            &sync.archive_revision,
            m1,
            &format!("{archive}.{suffix}"),
        )?;
    }
    require_same_git_blob(root, &sync.finish_revision, m1, &verification_path)?;
    let main_ref = format!(
        "refs/remotes/{}/{}",
        followup.base_remote, followup.base_branch
    );
    let current = git_text(root, &["rev-parse", "--verify", &main_ref])
        .ok_or_else(|| post_merge_sync_error(root, "cannot resolve current main"))?;
    if !is_ancestor(root, m1, &current)? {
        return Err(post_merge_sync_error(
            root,
            "current main does not contain the reviewed sync merge",
        ));
    }
    Ok(())
}

pub(super) fn git_path_exists(root: &Path, rev: &str, path: &str) -> bool {
    git_text(root, &["rev-parse", "--verify", &format!("{rev}:{path}")]).is_some()
}

pub(super) fn single_parent(root: &Path, rev: &str) -> Result<String, ObserverError> {
    let (_, parents) = commit_tree_and_parents(root, rev)?;
    if parents.len() != 1 {
        return Err(post_merge_sync_error(
            root,
            "lifecycle revision must have exactly one parent",
        ));
    }
    Ok(parents[0].clone())
}

fn require_same_git_blob_at(
    root: &Path,
    a: &str,
    ap: &str,
    b: &str,
    bp: &str,
) -> Result<(), ObserverError> {
    if git_blob_bytes(root, a, ap)? != git_blob_bytes(root, b, bp)? {
        return Err(post_merge_sync_error(
            root,
            format!("immutable artifact changed: {ap} -> {bp}"),
        ));
    }
    Ok(())
}

pub(super) fn prove_clean_merge(
    root: &Path,
    base: &str,
    head: &str,
    merge: &str,
) -> Result<(), ObserverError> {
    require_exact_parent_chain(root, merge, &[base, head])?;
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["merge-tree", "--write-tree", base, head])
        .output()
        .map_err(|source| ObserverError::Read {
            path: root.to_path_buf(),
            source,
        })?;
    if !output.status.success() {
        return Err(post_merge_sync_error(
            root,
            "merge result is conflicted or cannot be proven",
        ));
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let expected = stdout.lines().next().unwrap_or_default();
    if !valid_git_object_id(expected) || commit_tree_and_parents(root, merge)?.0 != expected {
        return Err(post_merge_sync_error(
            root,
            "actual merge tree contains unproven content",
        ));
    }
    Ok(())
}

pub(super) fn validate_absent_projection(
    root: &Path,
    id: &str,
    rev: &str,
) -> Result<(), ObserverError> {
    let paths = git_text(root, &["ls-tree", "-r", "--name-only", rev])
        .ok_or_else(|| post_merge_sync_error(root, "cannot inventory documentation"))?;
    let short = id.split('-').take(2).collect::<Vec<_>>().join("-");
    if paths.lines().any(|path| {
        path.starts_with(&format!("docs/work-items/{id}."))
            || path.starts_with(&format!("docs/work-items/{short}."))
            || path.starts_with(&format!("docs/work-items/{short}-"))
    }) {
        return Err(post_merge_sync_error(
            root,
            "absent projection has an existing Work Item page",
        ));
    }
    let grep = Command::new("git")
        .arg("-C")
        .arg(root)
        .args([
            "-c",
            "color.grep=false",
            "grep",
            "-I",
            "-n",
            "-F",
            "-e",
            id,
            "-e",
            &short,
            rev,
            "--",
            "docs/",
            "agents/",
        ])
        .output()
        .map_err(|source| ObserverError::Read {
            path: root.into(),
            source,
        })?;
    match grep.status.code() {
        Some(1) => return Ok(()),
        Some(0) => {}
        _ => {
            return Err(post_merge_sync_error(
                root,
                "cannot inspect documentation references",
            ));
        }
    }
    for line in String::from_utf8_lossy(&grep.stdout).lines() {
        let fields = line.splitn(4, ':').collect::<Vec<_>>();
        if fields.len() != 4 {
            return Err(post_merge_sync_error(
                root,
                "documentation observation is malformed",
            ));
        }
        let path = fields[1];
        let text = fields[3];
        if (path.contains("reference-parity")
            && text
                .split(|c: char| !c.is_ascii_alphanumeric() && c != '-')
                .any(|token| token == short || token == id))
            || text.contains(&format!(".ai/work-items/active/{id}"))
        {
            return Err(post_merge_sync_error(
                root,
                "absent projection has a parity entry or active document reference",
            ));
        }
    }
    Ok(())
}

pub(super) struct SignedLayoutEvidence {
    oid: String,
    pub(super) bytes: Vec<u8>,
    json: serde_json::Value,
}

pub(super) struct ValidatedSignedLayoutDispatch {
    pub(super) dispatch_path: String,
    pub(super) evidence: SignedLayoutEvidence,
    attestation: crate::verification_admission::VerificationAttestation,
    pub(super) predecessor_verification_oid: Option<String>,
    pub(super) predecessor_outcome_exists: bool,
}

pub(super) fn validate_layout_attempt_history(
    root: &Path,
    id: &str,
    source: &str,
    finish_parent: &str,
    finish: &str,
    merge: &str,
    signed_dispatch_eligible: bool,
) -> Result<Option<ValidatedSignedLayoutDispatch>, ObserverError> {
    let bindings = finish_attempt_bindings(root, id, source, finish)?;
    let prefix = format!(".ai/evidence/{id}.verification-attempt.");
    let range = format!("{source}..{finish_parent}");
    let commits = git_text(root, &["rev-list", "--first-parent", "--reverse", &range])
        .ok_or_else(|| post_merge_sync_error(root, "cannot enumerate lifecycle history"))?;
    let mut previous = source.to_owned();
    for commit in commits.lines() {
        require_exact_parent_chain(root, commit, &[&previous])?;
        let changes = git_text(
            root,
            &[
                "diff-tree",
                "--no-commit-id",
                "--name-status",
                "--no-renames",
                "-r",
                &previous,
                commit,
            ],
        )
        .ok_or_else(|| post_merge_sync_error(root, "cannot inspect lifecycle history"))?;
        if changes.is_empty()
            || changes
                .lines()
                .any(|line| !line.starts_with(&format!("A\t{prefix}")))
        {
            return Err(post_merge_sync_error(
                root,
                "pre-lifecycle history may only append immutable attempts",
            ));
        }
        let expected = changes
            .lines()
            .map(|line| format!("A:{}", line.split_once('\t').unwrap().1))
            .collect::<Vec<_>>();
        validate_stage_changes(root, commit, &expected)?;
        previous = commit.to_owned();
    }
    if previous != finish_parent {
        return Err(post_merge_sync_error(
            root,
            "lifecycle parent is not the declared source chain",
        ));
    }
    let paths = git_text(root, &["ls-tree", "-r", "--name-only", finish_parent])
        .ok_or_else(|| post_merge_sync_error(root, "cannot inventory immutable attempts"))?;
    for path in paths.lines().filter(|p| p.starts_with(&prefix)) {
        require_same_git_blob(root, finish_parent, finish, path)?;
        require_same_git_blob(root, finish_parent, merge, path)?;
    }
    let verification_path = format!(".ai/evidence/{id}.verification.json");
    let verification = git_json(root, finish, &verification_path)?;
    let changed_verification = git_blob_bytes(root, source, &verification_path).ok()
        != git_blob_bytes(root, finish, &verification_path).ok();
    let signed_attempt =
        if changed_verification && verification.get("verificationAdmission").is_some() {
            Some(crate::verification_admission::attested_attempt_path(
                root,
                id,
                &verification,
            )?)
        } else {
            None
        };
    let mut successful_attempt_binds_receipt = false;
    for path in layout_new_attempt_paths(root, id, source, finish)? {
        let suffix = path
            .strip_prefix(&prefix)
            .and_then(|s| s.strip_suffix(".json"))
            .unwrap_or_default();
        let attempt = git_json(root, finish, &path)?;
        if !finish_attempt_matches(&attempt, suffix, id, &bindings) {
            return Err(post_merge_sync_error(
                root,
                "new attempt has invalid identity or execution binding",
            ));
        }
        validate_finish_checkpoint_parent(root, finish, merge, &attempt, id, &bindings)?;
        require_same_git_blob(root, finish, merge, &path)?;
        if attempt["passed"] == true
            && attempt["state"] == "execution_completed"
            && attempt["receipt"] == verification["receipt"]
            && signed_attempt
                .as_deref()
                .is_none_or(|signed| signed == path)
        {
            successful_attempt_binds_receipt = true;
        }
    }
    if changed_verification && !successful_attempt_binds_receipt {
        return Err(post_merge_sync_error(
            root,
            "changed verification requires a new successful immutable attempt with the exact receipt",
        ));
    }
    if signed_dispatch_eligible && let Some(signed_attempt) = signed_attempt {
        return signed_layout_dispatch(
            root,
            id,
            SignedLayoutRevisions {
                parent: finish_parent,
                finish,
                merge,
            },
            &verification,
            &signed_attempt,
            &bindings,
        );
    }
    Ok(None)
}

struct SignedLayoutRevisions<'a> {
    parent: &'a str,
    finish: &'a str,
    merge: &'a str,
}

fn signed_layout_dispatch(
    root: &Path,
    id: &str,
    revisions: SignedLayoutRevisions<'_>,
    evidence: &serde_json::Value,
    signed_attempt: &str,
    bindings: &FinishAttemptBindings,
) -> Result<Option<ValidatedSignedLayoutDispatch>, ObserverError> {
    let SignedLayoutRevisions {
        parent,
        finish,
        merge,
    } = revisions;
    let dispatch_prefix = format!(
        ".ai/evidence/{id}.{}.",
        crate::VERIFICATION_DISPATCH_FILE_KIND
    );
    let paths = &evidence["verificationAdmission"]["binding"]["observedChangedPaths"];
    if paths.as_array().is_none_or(|paths| {
        paths.iter().all(|path| {
            path.as_str()
                .is_none_or(|path| !path.starts_with(&dispatch_prefix))
        })
    }) {
        return Ok(None);
    }
    let invalid = || {
        post_merge_sync_error(
            root,
            "signed finish dispatch is not bound to its exact single-node terminal execution",
        )
    };
    let git = cockpit_git::GitRepository::discover(root).map_err(|_| invalid())?;
    let verification_path = format!(".ai/evidence/{id}.verification.json");
    let committed_evidence =
        signed_layout_evidence(&git, finish, &verification_path).map_err(|()| invalid())?;
    if &committed_evidence.json != evidence {
        return Err(invalid());
    }
    let (attempt_oid, attempt) =
        signed_layout_json(&git, finish, signed_attempt).map_err(|()| invalid())?;
    let attempt_id =
        crate::verification_admission::exact_attempt(root, &committed_evidence.json, &attempt)?;
    let proof = crate::verification_admission::historical_admission(
        root,
        &committed_evidence.json,
        attempt_id,
    )?;
    let suffix = |prefix: &str, path: &str| {
        let suffix = path.strip_prefix(prefix)?.strip_suffix(".json")?;
        let digest = format!("sha256:{suffix}").parse::<Digest>().ok()?;
        (digest.as_str().strip_prefix("sha256:") == Some(suffix)).then(|| suffix.to_owned())
    };
    let Some(path) =
        single_signed_dispatch_path(&proof.binding.observed_changed_paths, &dispatch_prefix)
            .map_err(|()| invalid())?
    else {
        return Ok(None);
    };
    let digest = suffix(&dispatch_prefix, path).ok_or_else(invalid)?;
    if signed_layout_blob_oid(&git, parent, path)
        .map_err(|()| invalid())?
        .is_some()
    {
        return Ok(None);
    }
    let (dispatch_oid, dispatch) =
        signed_layout_json(&git, finish, path).map_err(|()| invalid())?;
    if !finish_checkpoint_matches_kind(&dispatch, &digest, id, bindings, true) {
        return Err(invalid());
    }
    let attempt_prefix = format!(".ai/evidence/{id}.verification-attempt.");
    let mut eligible_terminal = None;
    for attempt_path in &proof.binding.observed_changed_paths {
        let Some(digest) = suffix(&attempt_prefix, attempt_path) else {
            continue;
        };
        let (terminal_oid, terminal) =
            signed_layout_json(&git, finish, attempt_path).map_err(|()| invalid())?;
        if terminal["state"] != "node_execution_completed"
            || terminal["executionId"] != dispatch["executionId"]
        {
            continue;
        }
        if eligible_terminal.is_some()
            || !finish_checkpoint_matches(&terminal, &digest, id, bindings)
            || !signed_terminal_matches_dispatch(
                &terminal,
                &dispatch,
                &committed_evidence.json["receipt"],
            )
        {
            return Err(invalid());
        }
        eligible_terminal = Some((attempt_path, terminal_oid));
    }
    let (terminal_path, terminal_oid) = eligible_terminal.ok_or_else(invalid)?;
    for (path, expected) in [
        (verification_path.as_str(), committed_evidence.oid.clone()),
        (signed_attempt, attempt_oid),
        (terminal_path.as_str(), terminal_oid),
        (path, dispatch_oid),
    ] {
        if signed_layout_blob_oid(&git, merge, path)
            .map_err(|()| invalid())?
            .as_deref()
            != Some(expected.as_str())
        {
            return Err(invalid());
        }
    }
    let predecessor_verification_oid =
        signed_layout_blob_oid(&git, parent, &verification_path).map_err(|()| invalid())?;
    let predecessor_outcome_exists = signed_layout_blob_oid(
        &git,
        parent,
        &format!(".ai/work-items/active/{id}.outcome.json"),
    )
    .map_err(|()| invalid())?
    .is_some();
    Ok(Some(ValidatedSignedLayoutDispatch {
        dispatch_path: path.to_owned(),
        evidence: committed_evidence,
        attestation: proof,
        predecessor_verification_oid,
        predecessor_outcome_exists,
    }))
}

pub(super) fn signed_layout_blob_oid(
    git: &cockpit_git::GitRepository,
    revision: &str,
    path: &str,
) -> Result<Option<String>, ()> {
    let tree = cockpit_git::with_read_only_observation(|| {
        git.committed_path_bounded(revision, path, 1024)
    })
    .map_err(|_| ())?;
    if !tree.success {
        return Err(());
    }
    if tree.stdout.is_empty() {
        return Ok(None);
    }
    let entry = tree.stdout.strip_suffix(&[0]).ok_or(())?;
    let (metadata, literal_path) = std::str::from_utf8(entry)
        .map_err(|_| ())?
        .split_once('\t')
        .ok_or(())?;
    let oid = metadata
        .strip_prefix("100644 blob ")
        .filter(|oid| valid_git_object_id(oid))
        .ok_or(())?;
    if literal_path != path {
        return Err(());
    }
    Ok(Some(oid.to_owned()))
}

pub(super) fn signed_layout_json(
    git: &cockpit_git::GitRepository,
    revision: &str,
    path: &str,
) -> Result<(String, serde_json::Value), ()> {
    let entry = signed_layout_evidence(git, revision, path)?;
    Ok((entry.oid, entry.json))
}

fn signed_layout_evidence(
    git: &cockpit_git::GitRepository,
    revision: &str,
    path: &str,
) -> Result<SignedLayoutEvidence, ()> {
    let oid = signed_layout_blob_oid(git, revision, path)?.ok_or(())?;
    let bytes = cockpit_git::with_read_only_observation(|| {
        git.blob_bounded(&oid, MAX_EXTERNAL_EVIDENCE_BYTES)
    })
    .map_err(|_| ())?;
    if !bytes.success {
        return Err(());
    }
    crate::reject_duplicate_json_keys(&bytes.stdout).map_err(|_| ())?;
    let json = serde_json::from_slice(&bytes.stdout).map_err(|_| ())?;
    Ok(SignedLayoutEvidence {
        oid,
        bytes: bytes.stdout,
        json,
    })
}

pub(super) fn single_signed_dispatch_path<'a>(
    paths: &'a [String],
    prefix: &str,
) -> Result<Option<&'a str>, ()> {
    let mut matches = paths.iter().filter(|path| path.starts_with(prefix));
    let first = matches.next().map(String::as_str);
    if matches.next().is_some() {
        Err(())
    } else {
        Ok(first)
    }
}

pub(super) fn signed_terminal_matches_dispatch(
    terminal: &serde_json::Value,
    dispatch: &serde_json::Value,
    receipt: &serde_json::Value,
) -> bool {
    let timestamp = |value: &serde_json::Value| {
        value["createdAt"]
            .as_str()
            .and_then(|time| chrono::DateTime::parse_from_rfc3339(time).ok())
    };
    let chronological = timestamp(dispatch)
        .zip(timestamp(terminal))
        .is_some_and(|(begin, end)| begin <= end);
    let single_spawned = |records: &serde_json::Value| matches!(records.as_array().map(Vec::as_slice), Some([record]) if record["spawned"] == true);
    chronological
        && dispatch["state"] == crate::VERIFICATION_DISPATCH_ADMITTED
        && terminal["state"] == "node_execution_completed"
        && terminal["executionId"] == dispatch["executionId"]
        && terminal["commands"] == dispatch["commands"]
        && receipt["nodesPlanned"] == 1
        && receipt["nodesExecuted"] == 1
        && receipt["nodesReused"] == 0
        && receipt["passed"] == true
        && receipt["processesSpawned"] == 1
        && single_spawned(&receipt["executionRecords"])
        && terminal["receipt"]["results"] == receipt["results"]
        && terminal["executionRecords"] == receipt["executionRecords"]
        && terminal["processesSpawned"] == receipt["processesSpawned"]
}

fn layout_new_attempt_paths(
    root: &Path,
    id: &str,
    source: &str,
    finish: &str,
) -> Result<Vec<String>, ObserverError> {
    let prefix = format!(".ai/evidence/{id}.verification-attempt.");
    let paths = git_text(root, &["ls-tree", "-r", "--name-only", finish])
        .ok_or_else(|| post_merge_sync_error(root, "cannot inventory new attempts"))?;
    Ok(paths
        .lines()
        .filter(|p| p.starts_with(&prefix) && !git_path_exists(root, source, p))
        .map(str::to_owned)
        .collect())
}

pub(super) fn analysis_recipe_source_matches(historical: &[u8], compiled: &[u8]) -> bool {
    let normalized = |bytes: &[u8]| {
        bytes
            .iter()
            .enumerate()
            .filter_map(|(i, b)| (!(*b == b'\r' && bytes.get(i + 1) == Some(&b'\n'))).then_some(*b))
            .collect::<Vec<_>>()
    };
    let historical = normalized(historical);
    let compiled = normalized(compiled);
    if historical == compiled {
        return true;
    }
    if historical.contains(&b'\r') || compiled.contains(&b'\r') {
        return false;
    }
    let (Some(historical_v1), Some(compiled_v1)) = (
        historical_analysis_recipe_projection(&historical),
        historical_analysis_recipe_projection(&compiled),
    ) else {
        return false;
    };
    if historical_v1 == compiled_v1 {
        return true;
    }
    let historical_v1_digest = Digest::sha256_bytes(historical_v1.as_bytes()).to_string();
    let compiled_v1_digest = Digest::sha256_bytes(compiled_v1.as_bytes()).to_string();
    const SUPPORTED_V1_TRANSITIONS: &[(&str, &str)] = &[(
        "sha256:4edadbd1f9a576490bcaf37f3276a1c4df60a2af8272d087dcb194f4ccc1bf40",
        "sha256:2c9adc8252be3327fe7c3d228248284041fd60fbe0572bdc504695afe5f73e2b",
    )];
    if SUPPORTED_V1_TRANSITIONS.iter().any(|(previous, current)| {
        *previous == historical_v1_digest && *current == compiled_v1_digest
    }) {
        return true;
    }

    let (Some(historical_v2), Some(compiled_v2)) = (
        production_analysis_recipe_projection_v2(&historical),
        production_analysis_recipe_projection_v2(&compiled),
    ) else {
        return false;
    };
    if historical_v2 == compiled_v2 {
        return true;
    }
    let historical_v2_digest = Digest::sha256_bytes(historical_v2.as_bytes()).to_string();
    let compiled_v2_digest = Digest::sha256_bytes(compiled_v2.as_bytes()).to_string();
    const SUPPORTED_V2_TRANSITIONS: &[(&str, &str)] = &[
        (
            "sha256:74b36a4062476f015ffeb4e77176b18c6d9c3f75804f8f5524fbab742613f11b",
            "sha256:681a972d5228b8ff5a6adc9120a4e728f3c625f1e36ff1da4bdeb57abdf9548e",
        ),
        (
            "sha256:74b36a4062476f015ffeb4e77176b18c6d9c3f75804f8f5524fbab742613f11b",
            "sha256:83ce73337cd744c5febbd9f084226f37bb15a7d805eaab3e1d831cd50459de68",
        ),
        (
            "sha256:681a972d5228b8ff5a6adc9120a4e728f3c625f1e36ff1da4bdeb57abdf9548e",
            "sha256:83ce73337cd744c5febbd9f084226f37bb15a7d805eaab3e1d831cd50459de68",
        ),
    ];
    SUPPORTED_V2_TRANSITIONS.iter().any(|(previous, current)| {
        *previous == historical_v2_digest && *current == compiled_v2_digest
    })
}

fn historical_analysis_recipe_projection(source: &[u8]) -> Option<String> {
    analysis_recipe_projection(source, false)
}

fn production_analysis_recipe_projection_v2(source: &[u8]) -> Option<String> {
    analysis_recipe_projection(source, true)
}

fn analysis_recipe_projection(source: &[u8], omit_test_only_items: bool) -> Option<String> {
    use syn::spanned::Spanned;

    let source = std::str::from_utf8(source).ok()?;
    let module = syn::parse_file(source).ok()?;
    let mut omitted = Vec::new();
    let mut writer_count = 0;
    let mut caller_writer_count = 0;
    let mut digest_count = 0;
    let mut implementation_count = 0;
    let mut obsolete_import_count = 0;
    for item in &module.items {
        if omit_test_only_items && exact_top_level_cfg_test_item(item)? {
            omitted.push(item.span().byte_range());
            continue;
        }
        if let syn::Item::Fn(function) = item {
            match function.sig.ident.to_string().as_str() {
                "record_work_item_material_review" => {
                    if !historical_writer_has_only_local_effects(function) {
                        return None;
                    }
                    writer_count += 1;
                    omitted.push(item.span().byte_range());
                }
                "record_work_item_material_review_with_caller" => {
                    if !historical_writer_has_only_local_effects(function) {
                        return None;
                    }
                    caller_writer_count += 1;
                    omitted.push(item.span().byte_range());
                }
                "implementation_digest_from_sources" => digest_count += 1,
                "analysis_implementation_digest" => implementation_count += 1,
                _ => {}
            }
        }
        if let syn::Item::Use(import) = item
            && import.attrs.is_empty()
            && matches!(import.vis, syn::Visibility::Inherited)
            && import.leading_colon.is_none()
            && let syn::UseTree::Path(path) = &import.tree
            && path.ident == "super"
            && let syn::UseTree::Group(group) = path.tree.as_ref()
        {
            for pair in group.items.pairs() {
                if let syn::UseTree::Name(name) = pair.value()
                    && name.ident == "require_current_action_admission"
                {
                    obsolete_import_count += 1;
                    let comma = pair.punct()?;
                    omitted.push(name.span().byte_range().start..comma.span().byte_range().end);
                }
            }
        }
    }
    if writer_count != 1
        || caller_writer_count > 1
        || digest_count != 1
        || implementation_count != 1
        || obsolete_import_count > 1
    {
        return None;
    }
    omitted.sort_unstable_by_key(|range| range.start);
    if omitted.windows(2).any(|pair| pair[0].end > pair[1].start) {
        return None;
    }
    let mut projection = source.to_owned();
    for range in omitted.into_iter().rev() {
        if range.start > range.end
            || range.end > projection.len()
            || !projection.is_char_boundary(range.start)
            || !projection.is_char_boundary(range.end)
        {
            return None;
        }
        projection.replace_range(range, "");
    }
    projection
        .parse::<proc_macro2::TokenStream>()
        .ok()
        .map(|tokens| tokens.to_string())
}

fn exact_top_level_cfg_test_item(item: &syn::Item) -> Option<bool> {
    let attrs = match item {
        syn::Item::Const(value) => &value.attrs,
        syn::Item::Enum(value) => &value.attrs,
        syn::Item::ExternCrate(value) => &value.attrs,
        syn::Item::Fn(value) => &value.attrs,
        syn::Item::ForeignMod(value) => &value.attrs,
        syn::Item::Impl(value) => &value.attrs,
        syn::Item::Macro(value) => &value.attrs,
        syn::Item::Mod(value) => &value.attrs,
        syn::Item::Static(value) => &value.attrs,
        syn::Item::Struct(value) => &value.attrs,
        syn::Item::Trait(value) => &value.attrs,
        syn::Item::TraitAlias(value) => &value.attrs,
        syn::Item::Type(value) => &value.attrs,
        syn::Item::Union(value) => &value.attrs,
        syn::Item::Use(value) => &value.attrs,
        syn::Item::Verbatim(_) => return None,
        _ => return None,
    };
    if attrs.len() != 1 {
        return Some(false);
    }
    let syn::Meta::List(meta) = &attrs[0].meta else {
        return Some(false);
    };
    if !meta.path.is_ident("cfg") {
        return Some(false);
    }
    Some(matches!(
        meta.parse_args::<syn::Meta>(),
        Ok(syn::Meta::Path(path)) if path.is_ident("test")
    ))
}

fn historical_writer_has_only_local_effects(function: &syn::ItemFn) -> bool {
    struct LocalWriter(bool);
    fn opaque_value_tokens_are_local(tokens: proc_macro2::TokenStream) -> bool {
        tokens.into_iter().all(|token| match token {
            proc_macro2::TokenTree::Group(group) => opaque_value_tokens_are_local(group.stream()),
            proc_macro2::TokenTree::Punct(punct) => !matches!(punct.as_char(), '#' | '!'),
            proc_macro2::TokenTree::Ident(ident) => ident != "macro_rules" && ident != "macro",
            proc_macro2::TokenTree::Literal(_) => true,
        })
    }
    impl<'ast> syn::visit::Visit<'ast> for LocalWriter {
        fn visit_item(&mut self, _: &'ast syn::Item) {
            self.0 = false;
        }
        fn visit_attribute(&mut self, attribute: &'ast syn::Attribute) {
            self.0 &= attribute.path().is_ident("doc");
        }
        fn visit_macro(&mut self, value: &'ast syn::Macro) {
            let names = value
                .path
                .segments
                .iter()
                .map(|segment| segment.ident.to_string())
                .collect::<Vec<_>>();
            self.0 &= value.path.leading_colon.is_none()
                && (names == ["format"] || names == ["serde_json", "json"])
                && value
                    .path
                    .segments
                    .iter()
                    .all(|segment| matches!(segment.arguments, syn::PathArguments::None))
                && opaque_value_tokens_are_local(value.tokens.clone());
        }
    }
    let mut visitor = LocalWriter(true);
    syn::visit::visit_item_fn(&mut visitor, function);
    visitor.0
}

const MATERIAL_REVIEW_SOURCE: &str = "crates/cockpit-repository/src/material_review.rs";

const LEGACY_MATERIAL_REVIEW_SOURCES: &[&str] = &[
    "Cargo.lock",
    "crates/cockpit-core/src/lib.rs",
    "crates/cockpit-git/src/lib.rs",
    "crates/cockpit-protocol/src/lib.rs",
    "crates/cockpit-protocol/src/contract_amendment.rs",
    "crates/cockpit-repository/Cargo.toml",
    "crates/cockpit-repository/src/governance_controls.rs",
    "crates/cockpit-repository/src/lib.rs",
    MATERIAL_REVIEW_SOURCE,
    "crates/cockpit-repository/src/rust_material.rs",
    "crates/cockpit-repository/src/status_projection.rs",
];

const PRE_SPLIT_MATERIAL_PRODUCTION_PROJECTION: &str =
    "sha256:1ac16621310411ea64ae6bec6c1df80ce40c480ee266e054f3e6681498dcc58a";
const SPLIT_MATERIAL_PRODUCTION_PROJECTION: &str =
    "sha256:cab4117891cf084c606165bbae341138b7e1ac38ccf845a331b561a3d0e296d2";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HistoricalMaterialRecipe {
    Legacy,
    BeforeInventory,
    CommittedInventory,
}

fn historical_material_recipe(source: &[u8], compiled: &[u8]) -> Option<HistoricalMaterialRecipe> {
    let projection_digest = |source| {
        production_analysis_recipe_projection_v2(source)
            .map(|projection| Digest::sha256_bytes(projection.as_bytes()).to_string())
    };
    let historical = projection_digest(source)?;
    let current = projection_digest(compiled)?;
    let projected = audited_historical_material_recipe(&historical, &current);
    projected.or_else(|| {
        analysis_recipe_source_matches(source, compiled).then_some(HistoricalMaterialRecipe::Legacy)
    })
}

fn audited_historical_material_recipe(
    historical: &str,
    current: &str,
) -> Option<HistoricalMaterialRecipe> {
    match (historical, current) {
        (PRE_SPLIT_MATERIAL_PRODUCTION_PROJECTION, SPLIT_MATERIAL_PRODUCTION_PROJECTION) => {
            Some(HistoricalMaterialRecipe::BeforeInventory)
        }
        (SPLIT_MATERIAL_PRODUCTION_PROJECTION, SPLIT_MATERIAL_PRODUCTION_PROJECTION) => {
            Some(HistoricalMaterialRecipe::CommittedInventory)
        }
        _ => None,
    }
}

fn committed_material_inventory(
    root: &Path,
    revision: &str,
) -> Result<std::collections::BTreeMap<String, String>, ObserverError> {
    use crate::material_source_inventory::{SOURCE_FILES, selects};

    let failure = |reason| post_merge_sync_error(root, reason);
    let git =
        cockpit_git::GitRepository::discover(root).map_err(|error| failure(error.to_string()))?;
    let result = git
        .committed_tree_bounded(revision, MAX_EXTERNAL_EVIDENCE_BYTES)
        .map_err(|error| failure(error.to_string()))?;
    if !result.success || !result.stdout.ends_with(&[0]) {
        return Err(failure(
            "historical material source inventory is unavailable".into(),
        ));
    }
    let mut inventory = std::collections::BTreeMap::new();
    for record in result.stdout[..result.stdout.len() - 1].split(|byte| *byte == 0) {
        let separator = record
            .iter()
            .position(|byte| *byte == b'\t')
            .ok_or_else(|| failure("historical material source tree entry is invalid".into()))?;
        let path_bytes = &record[separator + 1..];
        if !selects(&String::from_utf8_lossy(path_bytes)) {
            continue;
        }
        let path = std::str::from_utf8(path_bytes).map_err(|error| failure(error.to_string()))?;
        let header = std::str::from_utf8(&record[..separator])
            .map_err(|error| failure(error.to_string()))?;
        let mut metadata = header.split(' ');
        let mode = metadata.next();
        let kind = metadata.next();
        let oid = metadata.next();
        if !matches!(mode, Some("100644" | "100755"))
            || kind != Some("blob")
            || !oid.is_some_and(valid_git_object_id)
            || metadata.next().is_some()
        {
            return Err(failure(format!(
                "historical material source is not a regular blob: {path}"
            )));
        }
        let Some(oid) = oid else {
            return Err(failure(
                "historical material source blob identity is missing".into(),
            ));
        };
        if inventory.insert(path.to_owned(), oid.to_owned()).is_some() {
            return Err(failure(format!(
                "historical material inventory repeats {path}"
            )));
        }
    }
    if SOURCE_FILES
        .iter()
        .any(|path| !inventory.contains_key(*path))
    {
        return Err(failure(
            "required historical material source is missing".into(),
        ));
    }
    Ok(inventory)
}

fn historical_material_implementation_digest(
    root: &Path,
    reviewed: &str,
    current: &str,
    recipe: HistoricalMaterialRecipe,
) -> Result<Digest, ObserverError> {
    let mut sources = Vec::new();
    if recipe == HistoricalMaterialRecipe::CommittedInventory {
        let reviewed_sources = committed_material_inventory(root, reviewed)?;
        let current_sources = committed_material_inventory(root, current)?;
        if reviewed_sources != current_sources {
            return Err(post_merge_sync_error(
                root,
                "historical material inventory or immutable blob changed after its stage",
            ));
        }
        let git = cockpit_git::GitRepository::discover(root)
            .map_err(|error| post_merge_sync_error(root, error.to_string()))?;
        for (path, oid) in reviewed_sources {
            let blob = git
                .blob_bounded(&oid, MAX_EXTERNAL_EVIDENCE_BYTES)
                .map_err(|error| post_merge_sync_error(root, error.to_string()))?;
            if !blob.success {
                return Err(post_merge_sync_error(
                    root,
                    format!("historical material source blob is unavailable: {path}"),
                ));
            }
            sources.push((path, blob.stdout));
        }
    } else {
        let first = (recipe == HistoricalMaterialRecipe::BeforeInventory)
            .then_some("crates/cockpit-repository/src/test_finding_review.rs");
        for path in first
            .into_iter()
            .chain(LEGACY_MATERIAL_REVIEW_SOURCES.iter().copied())
        {
            require_same_git_blob(root, reviewed, current, path)?;
            sources.push((path.into(), git_blob_bytes(root, reviewed, path)?));
        }
    }
    let borrowed = sources
        .iter()
        .map(|(path, bytes)| (path.as_str(), bytes.as_slice()))
        .collect::<Vec<_>>();
    Ok(crate::material_review::implementation_digest_from_sources(
        &borrowed,
    ))
}

fn historical_material_request_digest(
    root: &Path,
    request: &crate::material_review::MaterialReviewRequest,
    recipe: HistoricalMaterialRecipe,
) -> Result<Digest, ObserverError> {
    if recipe != HistoricalMaterialRecipe::Legacy {
        return crate::material_review::material_review_request_digest(request)
            .map_err(|error| post_merge_sync_error(root, error.to_string()));
    }
    let mut value = serde_json::to_value(request)
        .map_err(|error| post_merge_sync_error(root, error.to_string()))?;
    let fields = value.as_object_mut().ok_or_else(|| {
        post_merge_sync_error(root, "historical material request is not an object")
    })?;
    for key in ["requestDigest", "reviewedSourceHead", "reviewDiagnostic"] {
        fields.remove(key);
    }
    cockpit_protocol::digest_json(&serde_json::json!([
        "ai-cockpit:material-review-request:v1",
        value
    ]))
    .map_err(|error| post_merge_sync_error(root, error.to_string()))
}

#[cfg(test)]
mod historical_material_recipe_tests {
    use super::*;

    #[test]
    fn audited_legacy_recipe_projection_pairs_keep_distinct_formats() {
        let legacy_projection = PRE_SPLIT_MATERIAL_PRODUCTION_PROJECTION;
        let split_projection = SPLIT_MATERIAL_PRODUCTION_PROJECTION;
        assert_eq!(
            audited_historical_material_recipe(legacy_projection, split_projection),
            Some(HistoricalMaterialRecipe::BeforeInventory)
        );
        assert_eq!(
            audited_historical_material_recipe(split_projection, split_projection),
            Some(HistoricalMaterialRecipe::CommittedInventory)
        );
        assert_eq!(
            audited_historical_material_recipe(split_projection, legacy_projection),
            None
        );
        assert_eq!(
            audited_historical_material_recipe("unknown", split_projection),
            None
        );
    }

    #[test]
    fn current_unrecognized_writer_is_not_historical_recipe_authority() {
        let current = include_bytes!("../material_review.rs");
        assert_eq!(historical_material_recipe(current, current), None);
        let source = std::str::from_utf8(current).unwrap();
        let changed = source.replacen(
            "/material-analysis-sources.rs",
            "/unbound-analysis-sources.rs",
            1,
        );
        assert_ne!(changed, source);
        assert_eq!(
            historical_material_recipe(changed.as_bytes(), current),
            None
        );
    }

    fn commit(root: &Path) -> String {
        for args in [
            vec!["add", "--all"],
            vec![
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "commit",
                "-m",
                "material recipe fixture",
            ],
        ] {
            let output = Command::new("git")
                .arg("-C")
                .arg(root)
                .args(args)
                .output()
                .unwrap();
            assert!(output.status.success(), "{:?}", output);
        }
        git_text(root, &["rev-parse", "HEAD"]).unwrap()
    }

    #[test]
    fn committed_inventory_reconstructs_sorted_blobs_and_rejects_added_or_changed_source() {
        use crate::material_source_inventory::SOURCE_FILES;

        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        assert!(
            Command::new("git")
                .arg("-C")
                .arg(root)
                .args(["init", "--quiet"])
                .status()
                .unwrap()
                .success()
        );
        let nested = "crates/cockpit-core/src/synthetic/example.rs";
        let files: std::collections::BTreeMap<_, _> = SOURCE_FILES
            .iter()
            .copied()
            .chain(std::iter::once(nested))
            .map(|path| (path, format!("synthetic bytes for {path}")))
            .collect();
        for (path, bytes) in &files {
            let path = root.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, bytes).unwrap();
        }
        let reviewed = commit(root);
        let sources: Vec<_> = files
            .iter()
            .map(|(path, bytes)| (*path, bytes.as_bytes()))
            .collect();
        let expected = crate::material_review::implementation_digest_from_sources(&sources);
        let derive = |current: &str| {
            historical_material_implementation_digest(
                root,
                &reviewed,
                current,
                HistoricalMaterialRecipe::CommittedInventory,
            )
        };
        assert_eq!(derive(&reviewed).unwrap(), expected);
        fs::write(root.join("unrelated.txt"), "an unrelated change").unwrap();
        let unrelated = commit(root);
        assert_eq!(derive(&unrelated).unwrap(), expected);
        fs::write(root.join(nested), "changed material analyzer").unwrap();
        let changed = commit(root);
        assert!(derive(&changed).is_err());
        fs::write(root.join(nested), &files[nested]).unwrap();
        fs::write(
            root.join("crates/cockpit-core/src/synthetic/added.rs"),
            "added module",
        )
        .unwrap();
        let added = commit(root);
        assert!(derive(&added).is_err());
    }
}

fn apply_historical_material_projection(
    root: &Path,
    contract: &Contract,
    summary_path: &Path,
    decision: &mut cockpit_core::GovernanceDecision,
) -> Result<(), ObserverError> {
    use cockpit_protocol::{
        MaterialInspectionReviewDecisionInput, MaterialInspectionReviewDecisionReceipt,
    };
    let mut projection =
        crate::material_review::material_review_gate_projection(root, contract, summary_path)?;
    if projection
        .effective_unknowns
        .iter()
        .any(|s| s == "material_review_receipt_stale")
    {
        let summary: serde_json::Value = read_json(summary_path)?;
        let pointer = &summary["materialReviewReceipt"];
        let path = pointer["path"].as_str().ok_or_else(|| {
            post_merge_sync_error(root, "historical material receipt path missing")
        })?;
        if !path.starts_with(&format!(
            ".ai/evidence/material-inspection-review/{}/",
            contract.work_item_id
        )) || path.contains("..")
        {
            return Err(post_merge_sync_error(
                root,
                "historical material receipt path is foreign",
            ));
        }
        let bytes = crate::read_governance_bytes(root.join(path)).map_err(|source| {
            ObserverError::Read {
                path: root.join(path),
                source,
            }
        })?;
        if pointer["digest"] != Digest::sha256_bytes(&bytes).to_string() {
            return Err(post_merge_sync_error(
                root,
                "historical material receipt byte binding is invalid",
            ));
        }
        crate::reject_duplicate_json_keys(&bytes).map_err(|e| post_merge_sync_error(root, e))?;
        let receipt: MaterialInspectionReviewDecisionReceipt = serde_json::from_slice(&bytes)
            .map_err(|e| post_merge_sync_error(root, e.to_string()))?;
        receipt
            .validate_integrity()
            .map_err(|e| post_merge_sync_error(root, e))?;
        let mut request = crate::material_review::material_review_request(root, contract)
            .map_err(|e| post_merge_sync_error(root, e.to_string()))?;
        let reviewed = receipt.reviewed_source_head.as_deref().ok_or_else(|| {
            post_merge_sync_error(root, "historical reviewed source head missing")
        })?;
        if !is_ancestor(root, reviewed, &request.reviewed_source_head)? {
            return Err(post_merge_sync_error(
                root,
                "historical review source is not an ancestor",
            ));
        }
        let recipe_source = git_blob_bytes(root, reviewed, MATERIAL_REVIEW_SOURCE)?;
        let recipe =
            historical_material_recipe(&recipe_source, include_bytes!("../material_review.rs"))
                .ok_or_else(|| ObserverError::HistoricalMaterialRecipeUnsupported {
                    path: summary_path.to_path_buf(),
                })?;
        request.analysis_implementation_digest = historical_material_implementation_digest(
            root,
            reviewed,
            &request.reviewed_source_head,
            recipe,
        )?;
        let typed_contract_digest = request.contract_digest.clone();
        if recipe == HistoricalMaterialRecipe::Legacy {
            request.contract_digest = crate::contract_digest(&root.join(format!(
                ".ai/work-items/active/{}.contract.json",
                contract.work_item_id
            )))?;
        }
        request.reviewed_source_head = reviewed.into();
        request.request_digest = historical_material_request_digest(root, &request, recipe)?;
        let input = MaterialInspectionReviewDecisionInput {
            schema_version: receipt.schema_version,
            decision: receipt.decision,
            request_digest: receipt.request_digest.clone(),
            reviewer_actor: receipt.reviewer_actor.clone(),
            authority_source: receipt.authority_source.clone(),
            assurance: receipt.assurance,
            evidence_refs: receipt.evidence_refs.clone(),
            rationale: receipt.rationale.clone(),
            residual_risk: receipt.residual_risk.clone(),
        };
        if request.request_digest != receipt.request_digest
            || request.contract_digest != receipt.contract_digest
        {
            return Err(post_merge_sync_error(
                root,
                "historical review does not bind the original canonical Contract/request",
            ));
        }
        let original_contract_digest = request.contract_digest.clone();
        let original_request_digest = request.request_digest.clone();
        request.contract_digest = typed_contract_digest;
        request.request_digest = crate::material_review::material_review_request_digest(&request)
            .map_err(|error| post_merge_sync_error(root, error.to_string()))?;
        let mut typed_input = input;
        typed_input.request_digest = request.request_digest.clone();
        let mut validated = crate::material_review::validate_material_review_decision(
            contract,
            &request,
            &typed_input,
            &receipt.recorded_by,
            &receipt.recorded_at,
        )
        .map_err(|e| post_merge_sync_error(root, e.to_string()))?;
        validated.contract_digest = original_contract_digest;
        validated.request_digest = original_request_digest;
        validated.receipt_digest = validated
            .canonical_digest()
            .map_err(|e| post_merge_sync_error(root, e))?;
        if validated != receipt
            || pointer["receiptDigest"] != receipt.receipt_digest.to_string()
            || pointer["requestDigest"] != receipt.request_digest.to_string()
        {
            return Err(post_merge_sync_error(
                root,
                "historical material receipt does not bind its original request",
            ));
        }
        projection.effective_unknowns.retain(|s| {
            s != "material_review_receipt_stale"
                && s != "repository_material_inspection_unavailable"
        });
        projection.discharged_unknowns = vec!["repository_material_inspection_unavailable".into()];
        projection.review_receipt_digest = Some(receipt.receipt_digest);
        projection.review_assurance = Some(receipt.assurance);
    }
    let projection =
        crate::material_review::apply_material_review_projection_to_decision(projection, decision);
    if projection.blocked_by_finding
        || projection.projection_unavailable
        || !decision.unknowns.is_empty()
        || !decision.blockers.is_empty()
    {
        return Err(post_merge_sync_error(
            root,
            format!(
                "historical material projection remains blocked or unknown: blockers={:?}, unknowns={:?}, findings={:?}, unavailable={}, blocked={}",
                decision.blockers,
                decision.unknowns,
                projection.finding_codes,
                projection.projection_unavailable,
                projection.blocked_by_finding
            ),
        ));
    }
    Ok(())
}

mod archive_manifest_shape_rule;
mod archived_authority;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum SignedArchiveManifestKind {
    Ordinary,
    Protected,
}

pub(super) fn validate_layout_archive_manifest(
    root: &Path,
    id: &str,
    revision: &str,
    manifest: &serde_json::Value,
) -> Result<SignedArchiveManifestKind, ObserverError> {
    let keys = [
        "actorProvenance",
        "closeRequired",
        "createdAt",
        "files",
        "historicalArtifacts",
        "occurredAt",
        "protocolVersion",
        "recordedAt",
        "repositoryId",
        "runtimeDigest",
        "runtimeVersion",
        "state",
        "workItemId",
    ];
    use crate::outcome_render::{OUTCOME_TRANSPORT_ORIGIN_FIELD, OUTCOME_TRANSPORT_ORIGIN_VERSION};

    let origin = manifest.get(OUTCOME_TRANSPORT_ORIGIN_FIELD);
    let has_publication_authority = manifest
        .get(crate::lifecycle_lock_guard::archive_transaction::ARCHIVE_PUBLICATION_AUTHORITY_FIELD)
        .is_some();
    let valid_shape = manifest.as_object().is_some_and(|object| {
        let extras = object.len().saturating_sub(keys.len());
        (!has_publication_authority || origin.is_some())
            && archive_manifest_shape_rule::ordinary_archive_manifest_shape!(
                keys.iter().all(|key| object.contains_key(*key)),
                extras.saturating_sub(usize::from(has_publication_authority)),
                origin.is_some(),
                origin.and_then(serde_json::Value::as_u64)
                    == Some(OUTCOME_TRANSPORT_ORIGIN_VERSION)
            )
    });
    if !valid_shape
        || manifest["protocolVersion"] != 1
        || manifest["workItemId"] != id
        || manifest["repositoryId"] != repository_id(root).to_string()
        || manifest["state"] != "archived"
        || manifest["closeRequired"] != true
        || manifest["actorProvenance"] != "unknown"
        || manifest["historicalArtifacts"] != serde_json::json!([])
        || manifest["recordedAt"] != manifest["occurredAt"]
    {
        return Err(post_merge_sync_error(
            root,
            "ordinary archive lifecycle metadata is invalid or would weaken the real human close boundary",
        ));
    }
    let created_text = manifest["createdAt"].as_str().unwrap_or_default();
    let occurred_text = manifest["occurredAt"].as_str().unwrap_or_default();
    let created = chrono::DateTime::parse_from_rfc3339(created_text)
        .map_err(|_| post_merge_sync_error(root, "ordinary archive creation time is invalid"))?;
    let occurred = chrono::DateTime::parse_from_rfc3339(occurred_text)
        .map_err(|_| post_merge_sync_error(root, "ordinary archive occurrence time is invalid"))?;
    if !created_text.ends_with('Z')
        || !occurred_text.ends_with('Z')
        || created > occurred
        || created_text != created.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
    {
        return Err(post_merge_sync_error(
            root,
            "ordinary archive actor/time binding is invalid",
        ));
    }
    let mut files = serde_json::Map::new();
    let mut unprotected_contract = false;
    for (name, suffix) in [
        ("contract", "contract.json"),
        ("summary", "summary.json"),
        ("outcome", "outcome.json"),
        ("events", "events.jsonl"),
        ("taskReport", "task-report.json"),
        ("taskReportMarkdown", "task-report.md"),
    ] {
        let path = format!(".ai/work-items/archive/{id}.{suffix}");
        let bytes = git_blob_bytes(root, revision, &path)?;
        if name == "contract" {
            let raw = crate::parse_governance_json(&root.join(&path), &bytes)?;
            let contract: Contract = serde_json::from_value(raw).map_err(|error| {
                post_merge_sync_error(
                    root,
                    format!("ordinary archive Contract is invalid: {error}"),
                )
            })?;
            if manifest["repositoryId"].as_str() != Some(contract.repository_id.as_str())
                || contract.work_item_id != id
            {
                return Err(post_merge_sync_error(
                    root,
                    "ordinary archive Contract has different repository or Work Item identity",
                ));
            }
            if contract
                .governance_profile
                .as_ref()
                .is_some_and(|profile| !profile.is_object())
            {
                return Err(post_merge_sync_error(
                    root,
                    "ordinary archive Contract governance profile is invalid",
                ));
            }
            unprotected_contract = contract
                .task_authorization_policy()
                .map_err(|error| {
                    post_merge_sync_error(
                        root,
                        format!("ordinary archive Contract policy is invalid: {error}"),
                    )
                })?
                .is_none();
        }
        files.insert(format!("{name}Path"), path.into());
        files.insert(
            format!("{name}Digest"),
            Digest::sha256_bytes(&bytes).to_string().into(),
        );
    }
    if manifest["files"] != serde_json::Value::Object(files) {
        return Err(post_merge_sync_error(
            root,
            "ordinary archive artifact map is not the exact canonical set of paths and byte digests",
        ));
    }
    if has_publication_authority {
        if unprotected_contract {
            return Err(post_merge_sync_error(
                root,
                "ordinary archive lifecycle metadata includes publication authority for an unprotected Contract",
            ));
        }
        return Ok(SignedArchiveManifestKind::Protected);
    }
    if !archive_manifest_shape_rule::ordinary_archive_contract_policy!(
        valid_shape,
        unprotected_contract
    ) {
        return Err(ObserverError::HistoricalArchiveAuthorityUnavailable {
            path: root.join(format!(".ai/work-items/archive/{id}.archive.json")),
        });
    }
    Ok(SignedArchiveManifestKind::Ordinary)
}

fn unsupported_signed_historical_predecessor(root: &Path) -> ObserverError {
    post_merge_sync_error(
        root,
        "signed historical verification replay is unsupported for this predecessor; retain evidence without repeating the live writer",
    )
}

#[cfg(test)]
pub(super) fn validate_layout_finish_semantics(
    root: &Path,
    id: &str,
    parent: &str,
    finish: &str,
    archive: &str,
    combined: bool,
) -> Result<(), ObserverError> {
    validate_layout_finish_semantics_with_replay(root, id, parent, finish, archive, combined, None)
}

fn validate_layout_finish_semantics_with_replay(
    root: &Path,
    id: &str,
    parent: &str,
    finish: &str,
    archive: &str,
    combined: bool,
    validated_signed_dispatch: Option<ValidatedSignedLayoutDispatch>,
) -> Result<(), ObserverError> {
    use cockpit_core::DecisionState;
    use cockpit_protocol::{HumanBenefitReport, OutcomeState, OutcomeV2};
    let active = format!(".ai/work-items/active/{id}");
    let target = format!(
        ".ai/work-items/{}/{id}",
        if combined { "archive" } else { "active" }
    );
    let evidence_path = format!(".ai/evidence/{id}.verification.json");
    let manifest = git_json(
        root,
        archive,
        &format!(".ai/work-items/archive/{id}.archive.json"),
    )?;
    let manifest_kind = validate_layout_archive_manifest(root, id, archive, &manifest)?;
    let checkout = materialize_git_revision(root, parent)?;
    let isolated = &checkout.repository;
    if manifest_kind == SignedArchiveManifestKind::Protected {
        archived_authority::verify_if_protected(
            root,
            isolated,
            id,
            archived_authority::ArchiveRevisions {
                parent,
                finish,
                archive,
                combined,
            },
            &manifest,
        )?;
    }
    let contract_path = isolated.join(format!("{active}.contract.json"));
    let contract = read_contract(&contract_path)?;
    let snapshot = cockpit_git::GitRepository::discover(isolated)
        .and_then(|g| g.snapshot())
        .map_err(|e| post_merge_sync_error(root, e.to_string()))?;
    let finish_bound_usage = crate::finish_bound_usage_requested(&contract);
    let (mut summary, observed) = if finish_bound_usage && validated_signed_dispatch.is_some() {
        let invalid = || unsupported_signed_historical_predecessor(root);
        let git = cockpit_git::GitRepository::discover(root).map_err(|_| invalid())?;
        (
            signed_layout_json(&git, parent, &format!("{active}.summary.json"))
                .map_err(|()| invalid())?
                .1,
            signed_layout_json(&git, finish, &format!("{target}.summary.json"))
                .map_err(|()| invalid())?
                .1,
        )
    } else {
        (
            git_json(root, parent, &format!("{active}.summary.json"))?,
            git_json(root, finish, &format!("{target}.summary.json"))?,
        )
    };
    let historical_projection_policy_absent = observed["taskOutcomeProjectionPolicy"].is_null()
        && observed["lifecycleFacts"]["taskOutcomeProjectionFinishBinding"].is_null();
    let observed_projection_policy_absent = observed["taskOutcomeProjectionPolicy"].is_null();
    if !summary["taskOutcomeProjectionPolicy"].is_null() && observed_projection_policy_absent {
        return Err(post_merge_sync_error(
            root,
            "finish Task Outcome policy was removed from a fixed pre-finish Summary",
        ));
    }
    let (evidence, verification_bytes, original_admission, verification_changed, signed_first) =
        if let Some(validated) = validated_signed_dispatch.filter(|_| finish_bound_usage) {
            if combined
                || validated.predecessor_verification_oid.is_some()
                || validated.predecessor_outcome_exists
                || historical_projection_policy_absent
            {
                return Err(unsupported_signed_historical_predecessor(root));
            }
            (
                validated.evidence.json,
                validated.evidence.bytes,
                Some(validated.attestation),
                true,
                true,
            )
        } else {
            let evidence = git_json(root, finish, &evidence_path)?;
            let verification_bytes = git_blob_bytes(root, finish, &evidence_path)?;
            let original_admission = if evidence.get("verificationAdmission").is_some() {
                let attempt_path =
                    crate::verification_admission::attested_attempt_path(root, id, &evidence)?;
                let attempt = git_json(root, finish, &attempt_path)?;
                let attempt_id =
                    crate::verification_admission::exact_attempt(root, &evidence, &attempt)?;
                Some(crate::verification_admission::historical_admission(
                    root, &evidence, attempt_id,
                )?)
            } else {
                None
            };
            let verification_changed = git_blob_bytes(root, parent, &evidence_path).ok().as_ref()
                != Some(&verification_bytes);
            if verification_changed && finish_bound_usage && original_admission.is_some() {
                return Err(unsupported_signed_historical_predecessor(root));
            }
            (
                evidence,
                verification_bytes,
                original_admission,
                verification_changed,
                false,
            )
        };
    if verification_changed {
        let runtime = RuntimeContext {
            runtime_version: evidence["runtimeVersion"]
                .as_str()
                .ok_or_else(|| post_merge_sync_error(root, "verification Runtime version missing"))?
                .into(),
            runtime_digest: serde_json::from_value(evidence["runtimeDigest"].clone())
                .map_err(|e| post_merge_sync_error(root, e.to_string()))?,
            protocol_version: 1,
        };
        if let Some(proof) = original_admission.as_ref().filter(|_| signed_first) {
            crate::lifecycle::project_signed_historical_first_verification(
                isolated,
                &contract_path,
                &contract,
                crate::lifecycle::SignedHistoricalVerificationObservation {
                    snapshot: &snapshot,
                    observed_changed_paths: &proof.binding.observed_changed_paths,
                },
                &evidence,
                &runtime,
                &mut summary,
            )?;
            atomic_json(&isolated.join(format!("{active}.summary.json")), &summary)?;
        } else {
            crate::record_verification_with_caller(
                isolated,
                id,
                &evidence["receipt"],
                &runtime,
                &snapshot,
                original_admission.as_ref().map(|proof| &proof.caller),
            )?;
            summary = read_json(&isolated.join(format!("{active}.summary.json")))?;
            if let Some(proof) = &original_admission {
                summary["changedPaths"] = serde_json::json!(proof.binding.observed_changed_paths);
            }
        }
        if historical_projection_policy_absent && let Some(summary) = summary.as_object_mut() {
            summary.remove("taskOutcomeProjectionPolicy");
        }
        let refresh = observed["preflightAt"]
            .as_str()
            .and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok());
        let created = evidence["createdAt"]
            .as_str()
            .and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok());
        let completed = observed["updatedAt"]
            .as_str()
            .and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok());
        if !matches!((refresh, created, completed), (Some(r), Some(c), Some(f)) if c <= r && r <= f)
        {
            return Err(post_merge_sync_error(
                root,
                "verification refresh time is outside captured lifecycle bounds",
            ));
        }
        summary["preflightAt"] = observed["preflightAt"].clone();
    }
    fs::write(isolated.join(&evidence_path), &verification_bytes).map_err(|source| {
        ObserverError::Read {
            path: isolated.join(&evidence_path),
            source,
        }
    })?;

    let runtime = RuntimeContext {
        runtime_version: evidence["runtimeVersion"]
            .as_str()
            .ok_or_else(|| post_merge_sync_error(root, "verification Runtime version missing"))?
            .into(),
        runtime_digest: serde_json::from_value(evidence["runtimeDigest"].clone())
            .map_err(|e| post_merge_sync_error(root, e.to_string()))?,
        protocol_version: 1,
    };
    let mut raw = crate::governance_decision_for_pre_execution_boundary(
        isolated,
        &contract,
        &snapshot,
        Some(&runtime),
        None,
    )?;
    apply_historical_material_projection(
        isolated,
        &contract,
        &isolated.join(format!("{active}.summary.json")),
        &mut raw,
    )?;
    let decision = crate::apply_preflight_review_evidence(isolated, &contract, raw.clone(), false)?;
    if decision.state != DecisionState::Green {
        return Err(post_merge_sync_error(
            root,
            "captured preflight refresh does not admit finish",
        ));
    }
    let controls =
        crate::validate_work_item_governance_controls_with_runtime(isolated, id, &runtime)?;
    let gaps = crate::governance_controls::governance_controls_gaps_for_finish(&controls);
    if !gaps.is_empty() {
        return Err(post_merge_sync_error(
            root,
            format!(
                "historical finish governance controls do not admit finish: {}",
                gaps.join(", ")
            ),
        ));
    }
    if summary["preflightDecisionDigest"] != observed["preflightDecisionDigest"]
        || summary["preflightState"] != observed["preflightState"]
    {
        summary["preflightState"] = "green".into();
        summary["preflightDecisionDigest"] = cockpit_protocol::digest_json(
            &serde_json::to_value(raw).map_err(|e| post_merge_sync_error(root, e.to_string()))?,
        )
        .map_err(|e| post_merge_sync_error(root, e.to_string()))?
        .to_string()
        .into();
        summary["preflightContractDigest"] =
            crate::contract_digest(&contract_path)?.to_string().into();
        summary["preflightRepositorySnapshotDigest"] =
            crate::snapshot_digest(&snapshot)?.to_string().into();
        let refresh = observed["preflightAt"]
            .as_str()
            .and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok());
        let created = evidence["createdAt"]
            .as_str()
            .and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok());
        let completed = observed["updatedAt"]
            .as_str()
            .and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok());
        if !matches!((refresh, created, completed), (Some(r), Some(c), Some(f)) if c <= r && r <= f)
        {
            return Err(post_merge_sync_error(
                root,
                "preflight refresh time is outside captured verification/finish bounds",
            ));
        }
        summary["preflightAt"] = observed["preflightAt"].clone();
    }
    let fact = &observed["lifecycleFacts"]["finish"];
    let time = fact["occurredAt"]
        .as_str()
        .ok_or_else(|| post_merge_sync_error(root, "finish time is missing"))?;
    let parsed_time = chrono::DateTime::parse_from_rfc3339(time)
        .map_err(|_| post_merge_sync_error(root, "finish time is invalid"))?;
    let archive_time = manifest["occurredAt"]
        .as_str()
        .or_else(|| manifest["createdAt"].as_str())
        .and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok())
        .ok_or_else(|| post_merge_sync_error(root, "archive time is invalid"))?;
    if parsed_time > archive_time
        || manifest["createdAt"]
            .as_str()
            .and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok())
            .is_none_or(|t| t.timestamp() < parsed_time.timestamp())
        || summary["state"].as_str() != Some(SummaryState::Checkpointed.as_str())
        || summary["checkpointCount"] != 1
        || summary["preflightState"] != "green"
    {
        return Err(post_merge_sync_error(
            root,
            format!(
                "lifecycle state or time order is invalid: state={} checkpoint={} preflight={} finish={} archive={}",
                summary["state"],
                summary["checkpointCount"],
                summary["preflightState"],
                time,
                archive_time
            ),
        ));
    }
    if manifest["runtimeDigest"] != fact["runtimeDigest"]
        || manifest["runtimeVersion"] != fact["runtimeVersion"]
        || fact["runtimeDigest"] != evidence["runtimeDigest"]
        || fact["runtimeVersion"] != evidence["runtimeVersion"]
    {
        return Err(post_merge_sync_error(
            root,
            "finish/archive must preserve verification Runtime identity",
        ));
    }
    let retry = summary["recoveryRetryPending"] == true;
    let replace = retry || summary["verificationRecoveryReconciled"].as_str().is_some();
    for key in [
        "failedGate",
        "recoveryCondition",
        "outcomeState",
        "verificationRecoveryReconciled",
    ] {
        summary.as_object_mut().unwrap().remove(key);
    }
    summary["state"] = SummaryState::FinishReady.as_str().into();
    summary["updatedAt"] = time.into();
    summary["lifecycleFacts"]["finish"] = serde_json::json!({
        "eventType": "work_item_finished", "occurredAt": time, "recordedAt": time,
        "actorProvenance": "unknown", "runtimeDigest": evidence["runtimeDigest"], "runtimeVersion": evidence["runtimeVersion"]
    });
    let report_summary = summary.clone();
    if retry {
        for key in [
            "recoveryRetryPending",
            "recoveryRetryDecisionPath",
            "recoveryRetryDecisionDigest",
            "recoveryRetryContractDigest",
        ] {
            summary.as_object_mut().unwrap().remove(key);
        }
    }
    if crate::verification_evidence_state(isolated, &contract, &snapshot, false, None)?
        != crate::EvidenceState::Complete
    {
        return Err(post_merge_sync_error(
            root,
            "finish verification is not a complete historical receipt",
        ));
    }
    let report = crate::task_outcome_report(crate::TaskOutcomeReportInput {
        root: isolated,
        contract_path: &contract_path,
        contract: &contract,
        summary: Some(&report_summary),
        snapshot_digest: Some(crate::snapshot_digest(&snapshot)?),
        state: OutcomeState::Verified,
        decision_state: DecisionState::Green,
        summary_text: "Verification evidence passed; human-visible benefit remains explicitly unknown unless declared by the Work Item owner.",
        unknowns: &["user_visible_benefit_not_declared".into()],
        evidence_ref: &evidence_path,
        failed_gate_override: None,
        recovery_condition_override: None,
        historical: false,
        usage_cutoff: Some(time),
        closed_usage_validation: None,
    })?;
    let report_bytes = serde_json::to_vec_pretty(
        &serde_json::to_value(&report).map_err(|e| post_merge_sync_error(root, e.to_string()))?,
    )
    .map_err(|e| post_merge_sync_error(root, e.to_string()))?;
    let markdown = crate::task_outcome_markdown(&report).into_bytes();
    let actual_report_bytes = git_blob_bytes(root, finish, &format!("{target}.task-report.json"))?;
    if actual_report_bytes != report_bytes {
        return Err(crate::task_outcome_projection_mismatch(
            &root.join(format!("{target}.task-report.json")),
            "JSON",
            "ai-cockpit.task-outcome/schema-v1",
            &report_bytes,
            &actual_report_bytes,
        ));
    }
    let actual_markdown = git_blob_bytes(root, finish, &format!("{target}.task-report.md"))?;
    let projection_binding = if observed["taskOutcomeProjectionPolicy"].is_null() {
        if !observed["lifecycleFacts"]["taskOutcomeProjectionFinishBinding"].is_null() {
            return Err(post_merge_sync_error(
                root,
                "Task Outcome finish binding exists but its predecessor projection policy is missing or downgraded",
            ));
        }
        None
    } else {
        let policy: cockpit_protocol::TaskOutcomeProjectionPolicy = serde_json::from_value(
            observed["taskOutcomeProjectionPolicy"].clone(),
        )
        .map_err(|error| {
            post_merge_sync_error(
                root,
                format!("Task Outcome projection policy is invalid: {error}"),
            )
        })?;
        let source_digest =
            serde_json::from_value::<Digest>(evidence["repositorySnapshotDigest"].clone())
                .map_err(|error| post_merge_sync_error(root, error.to_string()))?;
        crate::validate_task_outcome_projection_policy(
            &policy,
            &contract.repository_id,
            id,
            &crate::contract_digest(&contract_path)?,
            &source_digest,
        )
        .map_err(|message| post_merge_sync_error(root, message))?;
        if policy.producer_runtime_version
            != evidence["runtimeVersion"].as_str().unwrap_or_default()
            || serde_json::from_value::<Digest>(evidence["runtimeDigest"].clone()).ok()
                != Some(policy.producer_runtime_digest.clone())
        {
            return Err(post_merge_sync_error(
                root,
                "Task Outcome projection policy producer Runtime differs from fixed verification evidence",
            ));
        }
        let expected_binding = cockpit_protocol::TaskOutcomeProjectionFinishBinding {
            schema_version: 1,
            projection_policy_digest: cockpit_protocol::digest_json(&policy)
                .map_err(|error| post_merge_sync_error(root, error.to_string()))?,
            task_report_json_digest: Digest::sha256_bytes(&report_bytes),
            task_report_markdown_digest: Digest::sha256_bytes(&markdown),
        };
        let observed_binding: cockpit_protocol::TaskOutcomeProjectionFinishBinding =
            serde_json::from_value(
                observed["lifecycleFacts"]["taskOutcomeProjectionFinishBinding"].clone(),
            )
            .map_err(|error| {
                post_merge_sync_error(
                    root,
                    format!("Task Outcome finish binding is missing or invalid: {error}"),
                )
            })?;
        if observed_binding != expected_binding
            || Digest::sha256_bytes(&actual_report_bytes)
                != expected_binding.task_report_json_digest
            || Digest::sha256_bytes(&actual_markdown)
                != expected_binding.task_report_markdown_digest
        {
            return Err(post_merge_sync_error(
                root,
                "Task Outcome policy/finish binding does not match canonical report digests",
            ));
        }
        Some(expected_binding)
    };
    if projection_binding.is_some() {
        if actual_markdown != markdown {
            return Err(crate::task_outcome_projection_mismatch(
                &root.join(format!("{target}.task-report.md")),
                "Markdown",
                "ai-cockpit.task-outcome-markdown/v2",
                &markdown,
                &actual_markdown,
            ));
        }
    } else {
        let fixed_runtime_version = evidence["runtimeVersion"].as_str().ok_or_else(|| {
            post_merge_sync_error(
                root,
                "fixed historical verification Runtime version is missing",
            )
        })?;
        let legacy_markdown =
            crate::task_outcome_markdown_legacy_for_runtime(&report, fixed_runtime_version)
                .map_err(|message| post_merge_sync_error(root, message))?
                .into_bytes();
        if actual_markdown != legacy_markdown {
            return Err(crate::task_outcome_projection_mismatch(
                &root.join(format!("{target}.task-report.md")),
                "Markdown",
                "ai-cockpit.task-outcome-markdown/v1",
                &legacy_markdown,
                &actual_markdown,
            ));
        }
    }
    if let Some(binding) = &projection_binding {
        summary["lifecycleFacts"]["taskOutcomeProjectionFinishBinding"] =
            serde_json::to_value(binding)
                .map_err(|error| post_merge_sync_error(root, error.to_string()))?;
    } else if let Some(facts) = summary["lifecycleFacts"].as_object_mut() {
        facts.remove("taskOutcomeProjectionFinishBinding");
    }
    reconcile_finish_process_cleanup(root, id, finish, &mut summary, &observed)?;
    let mut expected_summary = serde_json::to_vec_pretty(&summary)
        .map_err(|e| post_merge_sync_error(root, e.to_string()))?;
    if combined {
        expected_summary =
            crate::normalized_archive_artifact_bytes("summary.json", &expected_summary, id)?;
    }
    if expected_summary != git_blob_bytes(root, finish, &format!("{target}.summary.json"))? {
        let expected: serde_json::Value = serde_json::from_slice(&expected_summary)
            .map_err(|e| post_merge_sync_error(root, e.to_string()))?;
        let differences = expected
            .as_object()
            .unwrap()
            .keys()
            .filter(|k| observed.get(*k) != expected.get(*k))
            .cloned()
            .collect::<Vec<_>>()
            .join(", ");
        return Err(post_merge_sync_error(
            root,
            format!(
                "Summary contains changes outside the Runtime finish projection: {differences}"
            ),
        ));
    }
    let outcome = OutcomeV2 {
        schema_version: 2, repository_id: contract.repository_id.clone(), work_item_id: id.into(), state: OutcomeState::Verified,
        source_coverage: None,
        worldline_effect: None,
        probe_summary: None,
        decision_state: Some(DecisionState::Green), summary: "Verification evidence passed; human-visible benefit remains explicitly unknown unless declared by the Work Item owner.".into(),
        acceptance_results: contract.acceptance_criteria.clone(), unknowns: vec!["user_visible_benefit_not_declared".into()], evidence_refs: vec![evidence_path.clone()],
        human_benefit_report: HumanBenefitReport { state: OutcomeState::Unknown, user_visible_changes: vec![], affected_users: vec![], unknowns: vec!["user_visible_benefit_not_declared".into()], evidence_refs: vec![evidence_path.clone()] },
        task_outcome_report: Some(report.clone()), failed_gate: None, recovery_condition: None, recovery_decision: None, historical_status: None, governance_reasons: vec![], finalization: None,
    };
    let mut value =
        serde_json::to_value(outcome).map_err(|e| post_merge_sync_error(root, e.to_string()))?;
    value["protocolVersion"] = 1.into();
    value["state"] = "finish_ready".into();
    value["createdAt"] = time.into();
    value["verification"] =
        serde_json::json!({"status": "verified", "required": true, "evidencePath": evidence_path});
    value["evidenceDigest"] = cockpit_protocol::digest_json(&evidence)
        .map_err(|e| post_merge_sync_error(root, e.to_string()))?
        .to_string()
        .into();
    value["taskReportDigest"] = Digest::sha256_bytes(&report_bytes).to_string().into();
    value["taskReportMarkdownDigest"] = projection_binding
        .as_ref()
        .map(|binding| binding.task_report_markdown_digest.clone())
        .unwrap_or_else(|| Digest::sha256_bytes(&actual_markdown))
        .to_string()
        .into();
    let mut outcome_bytes = serde_json::to_vec_pretty(&value)
        .map_err(|e| post_merge_sync_error(root, e.to_string()))?;
    if combined {
        outcome_bytes =
            crate::normalized_archive_artifact_bytes("outcome.json", &outcome_bytes, id)?;
        if projection_binding.is_some() {
            let mut archived_outcome: serde_json::Value = serde_json::from_slice(&outcome_bytes)
                .map_err(|error| {
                    post_merge_sync_error(
                        root,
                        format!("normalized cutoff-bound Outcome is invalid: {error}"),
                    )
                })?;
            archived_outcome["taskOutcomeReport"] = serde_json::to_value(&report)
                .map_err(|error| post_merge_sync_error(root, error.to_string()))?;
            outcome_bytes = serde_json::to_vec_pretty(&archived_outcome)
                .map_err(|error| post_merge_sync_error(root, error.to_string()))?;
        }
    }
    if outcome_bytes != git_blob_bytes(root, finish, &format!("{target}.outcome.json"))? {
        return Err(post_merge_sync_error(
            root,
            "Outcome differs from the canonical finish/archive projection",
        ));
    }
    let event_path = isolated.join(format!("{active}.events.jsonl"));
    let old_events = crate::read_governance_bytes(&event_path).unwrap_or_default();
    let count = old_events
        .split(|b| *b == b'\n')
        .filter(|line| !line.is_empty())
        .count();
    let actual_events = git_blob_bytes(root, finish, &format!("{target}.events.jsonl"))?;
    let first_new = actual_events
        .split(|b| *b == b'\n')
        .filter(|line| !line.is_empty())
        .nth(count)
        .ok_or_else(|| post_merge_sync_error(root, "completion event is missing"))?;
    let first: serde_json::Value = serde_json::from_slice(first_new)
        .map_err(|e| post_merge_sync_error(root, e.to_string()))?;
    let event_time = first["timestamp"]
        .as_str()
        .ok_or_else(|| post_merge_sync_error(root, "completion event time is missing"))?;
    let parsed_event = chrono::DateTime::parse_from_rfc3339(event_time)
        .map_err(|_| post_merge_sync_error(root, "completion event time is invalid"))?;
    if parsed_event.timestamp() < parsed_time.timestamp() || parsed_event > archive_time {
        return Err(post_merge_sync_error(
            root,
            "completion event is outside lifecycle time bounds",
        ));
    }
    crate::append_task_outcome_events_at_with_binding(
        isolated,
        &contract,
        &report,
        replace,
        event_time,
        projection_binding.clone(),
    )?;
    let mut expected_events =
        crate::read_governance_bytes(&event_path).map_err(|source| ObserverError::Read {
            path: event_path,
            source,
        })?;
    if combined {
        expected_events =
            crate::normalized_archive_artifact_bytes("events.jsonl", &expected_events, id)?;
    }
    if expected_events != actual_events {
        return Err(post_merge_sync_error(
            root,
            "event stream differs from the canonical finish/archive projection",
        ));
    }
    Ok(())
}

pub(super) fn reconcile_finish_process_cleanup(
    root: &Path,
    id: &str,
    finish: &str,
    expected: &mut serde_json::Value,
    observed: &serde_json::Value,
) -> Result<(), ObserverError> {
    let old = expected.get("processCleanup");
    let new = observed.get("processCleanup");
    if old == new {
        return Ok(());
    }
    let invalid = || {
        post_merge_sync_error(
            root,
            "finish process Summary is not bound to immutable execution facts",
        )
    };
    let Some(new) = new else {
        return Err(invalid());
    };
    let Some(object) = new.as_object() else {
        return Err(invalid());
    };
    if object.len() != 2 || new["schemaVersion"] != 1 {
        return Err(invalid());
    }
    let Some(entries) = new["entries"].as_array() else {
        return Err(invalid());
    };
    let empty = Vec::new();
    let previous = if let Some(old) = old {
        if old["schemaVersion"] != 1 || old.as_object().is_none_or(|object| object.len() != 2) {
            return Err(invalid());
        }
        old["entries"].as_array().ok_or_else(invalid)?
    } else {
        &empty
    };
    if entries.len() <= previous.len() || entries[..previous.len()] != previous[..] {
        return Err(invalid());
    }
    let prefix = format!(".ai/evidence/{id}.verification-attempt.");
    let paths = git_text(root, &["ls-tree", "-r", "--name-only", finish]).ok_or_else(invalid)?;
    let mut checkpoints = Vec::new();
    for path in paths.lines().filter(|path| path.starts_with(&prefix)) {
        let checkpoint = git_json(root, finish, path)?;
        if checkpoint["kind"] != "verification_execution_checkpoint"
            || checkpoint["state"] != "node_execution_completed"
        {
            continue;
        }
        let Some(suffix) = path
            .strip_prefix(&prefix)
            .and_then(|value| value.strip_suffix(".json"))
        else {
            return Err(invalid());
        };
        let mut unsigned = checkpoint.clone();
        unsigned
            .as_object_mut()
            .ok_or_else(invalid)?
            .remove("checkpointId");
        let digest = cockpit_protocol::digest_json(&unsigned)
            .map_err(|_| invalid())?
            .to_string();
        if checkpoint["checkpointId"] != digest
            || digest.strip_prefix("sha256:") != Some(suffix)
            || checkpoint["workItemId"] != id
            || checkpoint["receipt"]["executionRecords"] != checkpoint["executionRecords"]
        {
            return Err(invalid());
        }
        checkpoints.push(checkpoint);
    }
    let mut seen = BTreeSet::new();
    for entry in previous {
        let (Some(execution_id), Some(node_id)) =
            (entry["executionId"].as_str(), entry["nodeId"].as_str())
        else {
            return Err(invalid());
        };
        if !seen.insert((execution_id, node_id)) {
            return Err(invalid());
        }
    }
    for entry in &entries[previous.len()..] {
        let Some(fields) = entry.as_object() else {
            return Err(invalid());
        };
        let (Some(execution_id), Some(node_id), Some(pid)) = (
            entry["executionId"].as_str(),
            entry["nodeId"].as_str(),
            entry["processId"].as_u64(),
        ) else {
            return Err(invalid());
        };
        if fields.len() != 13
            || pid == 0
            || pid > u32::MAX as u64
            || !seen.insert((execution_id, node_id))
            || entry["identityStrength"] != "numeric_pid_only"
            || !entry["platformIdentity"].is_null()
            || !matches!(
                entry["platform"].as_str(),
                Some("linux" | "macos" | "windows")
            )
        {
            return Err(invalid());
        }
        let (Some(started), Some(observed_at)) = (
            entry["startedAt"]
                .as_str()
                .and_then(|value| chrono::DateTime::parse_from_rfc3339(value).ok()),
            entry["observedAt"]
                .as_str()
                .and_then(|value| chrono::DateTime::parse_from_rfc3339(value).ok()),
        ) else {
            return Err(invalid());
        };
        if observed_at < started {
            return Err(invalid());
        }
        let matching = checkpoints
            .iter()
            .filter(|checkpoint| {
                checkpoint["executionId"] == execution_id
                    && checkpoint["runtimeDigest"] == entry["runtimeDigest"]
                    && checkpoint["commands"][0]["nodeId"] == node_id
            })
            .collect::<Vec<_>>();
        if matching.len() != 1 {
            return Err(invalid());
        }
        let records = matching[0]["executionRecords"]
            .as_array()
            .ok_or_else(invalid)?;
        let matching_records = records
            .iter()
            .filter(|record| record["nodeId"] == node_id && record["spawned"] == true)
            .collect::<Vec<_>>();
        if matching_records.len() != 1 {
            return Err(invalid());
        }
        let record = matching_records[0];
        let reaped = record["timedOut"] == false
            && (!record["exitCode"].is_null() || !record["terminationSignal"].is_null());
        if entry["state"]
            != if reaped {
                "direct_child_reaped"
            } else {
                "unknown"
            }
            || entry["directChildReaped"] != reaped
            || entry["unmanagedDescendantsUnproved"]
                != record["unmanagedDescendantsUnproved"]
                    .as_bool()
                    .unwrap_or(false)
            || entry["cleanupUncertainty"] != record["cleanupUncertainty"]
        {
            return Err(invalid());
        }
    }
    expected["processCleanup"] = new.clone();
    Ok(())
}

pub(super) fn require_configured_post_merge_target(
    root: &Path,
    receipt: &ResourceFinalizationReceipt,
    sync: &PostMergeSyncEvidence,
    expected_context: Option<&ResourceFinalizationContext>,
) -> Result<(), ObserverError> {
    use cockpit_protocol::superseded_review::HostedReview;

    if receipt.schema_version
        != cockpit_protocol::RESOURCE_FINALIZATION_EVIDENCE_OBSERVATION_SCHEMA_VERSION
    {
        return Ok(());
    }
    let mismatch = || {
        post_merge_sync_error(
            root,
            "configured post-merge base requires one exact fetch project and tracking ref",
        )
    };
    let context = expected_context
        .filter(|context| receipt.resource_context.as_ref() == Some(*context))
        .ok_or_else(mismatch)?;
    let source = &sync.source_pull_request;
    let followup = &sync.sync_pull_request;
    if context.is_provisional()
        || context.provider != receipt.provider
        || context.pull_request != source.url
        || receipt.pull_request != *source
        || context.base_branch != source.base_branch
        || context.base_remote != source.base_remote
        || context.base_branch != followup.base_branch
        || context.base_remote != followup.base_remote
        || receipt.branch.name == context.base_branch
        || receipt.branch.name != context.branch
        || receipt.worktree.branch != context.branch
        || receipt.worktree.path != context.worktree
        || receipt.branch.remote != context.base_remote
        || receipt.worktree.head_revision != followup.head_revision
        || receipt.branch.head_revision != followup.head_revision
        || sync.remote_branch_ref != format!("refs/heads/{}", context.branch)
        || followup.merge_commit.as_deref() != Some(sync.current_main_revision.as_str())
        || !valid_git_object_id(&sync.current_main_revision)
    {
        return Err(mismatch());
    }

    let source = HostedReview::parse(&receipt.provider, &source.url).ok_or_else(mismatch)?;
    let followup = HostedReview::parse(&receipt.provider, &followup.url).ok_or_else(mismatch)?;
    let git = cockpit_git::GitRepository::discover(root).map_err(|_| mismatch())?;
    let reference = format!(
        "refs/remotes/{}/{}",
        context.base_remote, context.base_branch
    );
    cockpit_git::with_read_only_observation(|| {
        if !source.same_project(&followup)
            || !git
                .unique_fetch_remote_url(&context.base_remote)
                .is_some_and(|endpoint| source.matches_configured_fetch_url(&endpoint))
        {
            return Err(mismatch());
        }
        let selected = crate::tracked_development_base::resolve_tracked_development_base(
            root,
            &cockpit_protocol::DevelopmentBaseSelection {
                remote: context.base_remote.clone(),
                branch: context.base_branch.clone(),
            },
        )
        .map_err(|_| mismatch())?;
        let tip = git
            .exact_commit_ref_bounded(&reference, 16 * 1024)
            .map_err(|_| mismatch())?;
        if selected.tracking_ref != reference
            || selected.remote_branch_ref != format!("refs/heads/{}", context.base_branch)
            || selected.revision != tip
            || !git
                .is_ancestor_bounded(&sync.current_main_revision, &tip, 16 * 1024)
                .map_err(|_| mismatch())?
        {
            return Err(mismatch());
        }
        Ok(())
    })
}

pub(crate) fn validate_post_merge_sync_repository_records(
    root: &Path,
    receipt: &ResourceFinalizationReceipt,
) -> Result<(), ObserverError> {
    if !receipt.is_post_merge_sync() {
        return Ok(());
    }
    let sync = receipt.post_merge_sync.as_ref().ok_or_else(|| {
        post_merge_sync_error(
            root,
            "schema-v2 finalization is missing postMergeSync evidence",
        )
    })?;
    if matches!(
        receipt.schema_version,
        cockpit_protocol::RESOURCE_FINALIZATION_LIFECYCLE_LAYOUT_SCHEMA_VERSION
            | cockpit_protocol::RESOURCE_FINALIZATION_EVIDENCE_OBSERVATION_SCHEMA_VERSION
    ) {
        validate_post_merge_layout_stages_for_schema(
            root,
            &receipt.work_item_id,
            sync,
            receipt.schema_version,
        )?;
    } else {
        validate_post_merge_sync_commit_stages(root, &receipt.work_item_id, sync)?;
    }
    validate_post_merge_sync_delegated_evidence(root, receipt, sync)
}

pub(super) fn validate_post_merge_sync_repository_evidence(
    root: &Path,
    receipt: &ResourceFinalizationReceipt,
) -> Result<(), ObserverError> {
    validate_post_merge_sync_repository_records(root, receipt)?;
    if receipt.is_post_merge_sync()
        && let Some(sync) = receipt.post_merge_sync.as_ref()
    {
        validate_post_merge_sync_local_state(root, receipt, sync)?;
    }
    Ok(())
}
