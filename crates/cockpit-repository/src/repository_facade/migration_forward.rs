use super::migration_completion_rule::{
    is_recorded_migration_member, may_resume_migration, migration_prefix_step,
};
use super::*;

pub(super) struct MigrationExecution<'a> {
    pub(super) root: &'a Path,
    pub(super) pinned: &'a PinnedRoot,
    pub(super) ai: &'a Dir,
    pub(super) migrations: &'a Dir,
    pub(super) pending: PendingMigration,
}

pub(super) fn lock_migration(migrations: &Dir, path: &Path) -> Result<fs::File, ObserverError> {
    use cap_fs_ext::{FollowSymlinks, OpenOptionsFollowExt};
    let lock = path.join(".migration.lock");
    let file = migrations
        .open_with(
            ".migration.lock",
            CapOpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .follow(FollowSymlinks::No),
        )
        .map_err(|source| ObserverError::Read {
            path: lock.clone(),
            source,
        })?
        .into_std();
    let metadata = file.metadata().map_err(|source| ObserverError::Read {
        path: lock.clone(),
        source,
    })?;
    if !metadata.is_file() || metadata.file_type().is_symlink() {
        return Err(state_error(
            &lock,
            "migration lock is not a regular owned file",
        ));
    }
    crate::coordination_store::lock_state_file_handle(file, &lock)
        .map_err(|error| state_error(&lock, format!("migration lock is unavailable: {error}")))
}

pub(super) fn read_migration_members(ai: &Dir, path: &Path) -> Result<[Vec<u8>; 3], ObserverError> {
    let read =
        |name| read_cap_file_nofollow_bounded(ai, name, &path.join(name), MIGRATION_MEMBER_LIMIT);
    Ok([
        read(PROTOCOL_FILES[0])?,
        read(PROTOCOL_FILES[1])?,
        read(PROTOCOL_FILES[2])?,
    ])
}

pub(super) fn member_bundle_digest(members: &[Vec<u8>; 3]) -> Digest {
    Digest::sha256_bytes(&members.each_ref().map(Vec::as_slice).join(&0))
}

pub(super) fn derive_migration_members(
    path: &Path,
    input: [&[u8]; 3],
    repository_id: &str,
    from_schema: u32,
    to_schema: u32,
) -> Result<([Vec<u8>; 3], SchemaMigrationStep, usize), ObserverError> {
    let unknown = || {
        state_error(
            path,
            "the current Runtime does not recognize or cannot re-derive this reviewed migration plan",
        )
    };
    let mut config: RepositoryConfig = toml::from_slice(input[0]).map_err(|_| unknown())?;
    let mut profile: AttachedProfile = serde_json::from_slice(input[1]).map_err(|_| unknown())?;
    let mut manifest: AgentInterfaceManifest =
        serde_json::from_slice(input[2]).map_err(|_| unknown())?;
    validate_protocol_version(config.protocol_version).map_err(|_| unknown())?;
    if config.repository_id != repository_id
        || profile.repository_id != repository_id
        || manifest.repository_id != repository_id
        || config.repository_schema_version != from_schema
        || profile.repository_schema_version != from_schema
        || manifest.repository_schema_version != from_schema
    {
        return Err(unknown());
    }
    let chain =
        repository_schema_migration_chain(from_schema, cockpit_protocol::REPOSITORY_SCHEMA_VERSION)
            .map_err(|_| unknown())?;
    let step = chain
        .first()
        .filter(|step| step.from_schema == from_schema && step.to_schema == to_schema)
        .ok_or_else(unknown)?
        .clone();
    config.repository_schema_version = to_schema;
    profile.repository_schema_version = to_schema;
    manifest.repository_schema_version = to_schema;
    let output = [
        render_repository_config(&path.join(PROTOCOL_FILES[0]), &config)?.into_bytes(),
        serde_json::to_vec_pretty(&profile).map_err(|_| unknown())?,
        serde_json::to_vec_pretty(&manifest).map_err(|_| unknown())?,
    ];
    if output
        .iter()
        .any(|member| member.len() as u64 > MIGRATION_MEMBER_LIMIT)
    {
        return Err(state_error(
            path,
            "derived migration member exceeds supported size",
        ));
    }
    Ok((output, step, chain.len()))
}

pub(super) fn require_migration_custody(
    pinned: &PinnedRoot,
    ai_path: &Path,
    ai: &Dir,
    migrations_path: &Path,
    migrations: &Dir,
    pending: &PendingMigration,
) -> Result<(), ObserverError> {
    pinned.require_current()?;
    let require_identity = |directory: &Dir, path: &Path, expected: [u64; 2]| {
        if directory_identity(path, directory)? != expected {
            return Err(state_error(
                path,
                "migration directory identity changed; preserve the original transaction",
            ));
        }
        Ok(())
    };
    let reopen_ai = || open_cap_directory_nofollow_strict(&pinned.directory()?, ".ai", ai_path);
    require_identity(ai, ai_path, pending.checkout_identity)?;
    require_identity(&reopen_ai()?, ai_path, pending.checkout_identity)?;

    require_identity(
        migrations,
        migrations_path,
        pending.migration_directory_identity,
    )?;
    let current_ai = reopen_ai()?;
    require_identity(&current_ai, ai_path, pending.checkout_identity)?;
    let current_migrations =
        open_cap_directory_nofollow_strict(&current_ai, "migrations", migrations_path)?;
    require_identity(
        &current_migrations,
        migrations_path,
        pending.migration_directory_identity,
    )?;
    pinned.require_current()
}

pub fn resume_pending_migration(
    root: &Path,
    runtime: &RuntimeContext,
) -> Result<Option<MigrationReceipt>, ObserverError> {
    resume_migration(root, runtime, &mut |_| Ok(()))
}

pub(super) fn migration_intent_path(
    path: &Path,
    pending: &PendingMigration,
) -> Result<(String, PathBuf), ObserverError> {
    if pending.migration_id.is_empty()
        || !pending
            .migration_id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    {
        return Err(state_error(
            path,
            "unsupported recorded migration identifier",
        ));
    }
    let name = format!("{}.intent", pending.migration_id);
    let path = path.join(&name);
    Ok((name, path))
}

pub(super) fn read_approved_migration_intent(
    migrations: &Dir,
    path: &Path,
    pending: &PendingMigration,
) -> Result<Vec<u8>, ObserverError> {
    let (name, intent_path) = migration_intent_path(path, pending)?;
    let bytes = serde_json::to_vec_pretty(pending)
        .map_err(|error| state_error(&intent_path, error.to_string()))?;
    let original = read_optional_cap_file_nofollow_bounded(
        migrations,
        &name,
        &intent_path,
        MIGRATION_RECORD_LIMIT,
    )?;
    let pointer_path = path.join(REPOSITORY_MIGRATION_PENDING_FILENAME);
    let pointer = read_optional_cap_file_nofollow_bounded(
        migrations,
        REPOSITORY_MIGRATION_PENDING_FILENAME,
        &pointer_path,
        MIGRATION_RECORD_LIMIT,
    )?;
    if !may_resume_migration!(
        original.as_deref(),
        pointer.as_deref(),
        bytes.as_slice(),
        |left: &[u8], right: &[u8]| left == right
    ) {
        return Err(state_error(
            &intent_path,
            "migration will not proceed: original approved intent is missing or does not match the pending pointer",
        ));
    }
    Ok(bytes)
}

pub(super) fn resume_migration(
    root: &Path,
    runtime: &RuntimeContext,
    after_publication: &mut impl FnMut(usize) -> Result<(), ObserverError>,
) -> Result<Option<MigrationReceipt>, ObserverError> {
    let root = migration_root(root)?;
    let Some(initial) = observed_pending(&root)? else {
        return Ok(None);
    };
    let pinned = PinnedRoot::open(&root)?;
    let ai_path = root.join(".ai");
    let ai = open_cap_directory_nofollow_strict(&pinned.directory()?, ".ai", &ai_path)?;
    let migrations_path = ai_path.join("migrations");
    let migrations = open_cap_directory_nofollow_strict(&ai, "migrations", &migrations_path)?;
    require_migration_custody(
        &pinned,
        &ai_path,
        &ai,
        &migrations_path,
        &migrations,
        &initial,
    )?;
    if let Err(error) = read_approved_migration_intent(&migrations, &migrations_path, &initial) {
        if observed_pending(&root)?.is_none() {
            return Ok(None);
        }
        return Err(error);
    }
    let _lock = lock_migration(&migrations, &migrations_path)?;
    let Some(pending) = observed_pending(&root)? else {
        return Ok(None);
    };
    finish_migration(
        MigrationExecution {
            root: &root,
            pinned: &pinned,
            ai: &ai,
            migrations: &migrations,
            pending,
        },
        runtime,
        after_publication,
    )
    .map(Some)
}

pub(super) fn finish_migration(
    execution: MigrationExecution<'_>,
    runtime: &RuntimeContext,
    after_publication: &mut impl FnMut(usize) -> Result<(), ObserverError>,
) -> Result<MigrationReceipt, ObserverError> {
    let MigrationExecution {
        root,
        pinned,
        ai,
        migrations,
        pending,
    } = execution;
    let ai_path = root.join(".ai");
    let migrations_path = ai_path.join("migrations");
    let marker = pending_path(root);
    let custody =
        || require_migration_custody(pinned, &ai_path, ai, &migrations_path, migrations, &pending);
    custody()?;
    require_quiescent_checkout(root, ai)?;
    let pending_bytes = read_approved_migration_intent(migrations, &migrations_path, &pending)?;
    let beginning = pending.original_members.clone().map(String::into_bytes);
    let (target, step, chain_length) = derive_migration_members(
        &ai_path,
        beginning.each_ref().map(Vec::as_slice),
        &pending.repository_id,
        pending.from_schema,
        pending.to_schema,
    )?;
    if pending.before_digest != member_bundle_digest(&beginning)
        || pending.after_digest != member_bundle_digest(&target)
        || pending.preserved_evidence_digest != preserved_evidence_digest(root)?
    {
        return Err(state_error(
            &marker,
            "recorded transition or preserved evidence differs; nothing was replayed",
        ));
    }
    let current = read_migration_members(ai, &ai_path)?;
    let next = observed_prefix(&ai_path, &current, &beginning, &target)?;
    let receipt_name = format!("{}.json", pending.migration_id);
    let receipt_path = migrations_path.join(&receipt_name);
    let prior_receipt = read_optional_cap_file_nofollow_bounded(
        migrations,
        &receipt_name,
        &receipt_path,
        MIGRATION_RECORD_LIMIT,
    )?;
    let mut expected = MigrationReceipt {
        schema_version: 1,
        migration_id: pending.migration_id.clone(),
        from_schema: pending.from_schema,
        to_schema: pending.to_schema,
        runtime_version: runtime.runtime_version.clone(),
        runtime_digest: runtime.runtime_digest.clone(),
        before_digest: pending.before_digest.clone(),
        after_digest: pending.after_digest.clone(),
        changes: PROTOCOL_FILES
            .iter()
            .map(|name| format!(".ai/{name}"))
            .collect(),
        result: "completed".into(),
        created_at: now(),
        step,
        chain_length,
        preserved_evidence_digest: pending.preserved_evidence_digest.clone(),
        preserved_paths: MIGRATION_PRESERVED_PATHS
            .iter()
            .map(|path| (*path).into())
            .collect(),
    };
    if let Some(bytes) = &prior_receipt {
        let recorded: MigrationReceipt = serde_json::from_slice(bytes)
            .map_err(|_| state_error(&receipt_path, "existing completion receipt is invalid"))?;
        expected
            .runtime_version
            .clone_from(&recorded.runtime_version);
        expected.runtime_digest.clone_from(&recorded.runtime_digest);
        expected.created_at.clone_from(&recorded.created_at);
        if next != PROTOCOL_FILES.len() || expected != recorded {
            return Err(state_error(
                &receipt_path,
                "existing completion receipt does not match the exact migration or its terminal members",
            ));
        }
    }
    custody()?;
    sync_cap_directory(migrations, &marker)?;
    for index in next..PROTOCOL_FILES.len() {
        custody()?;
        let name = PROTOCOL_FILES[index];
        let path = ai_path.join(name);
        if read_cap_file_nofollow_bounded(ai, name, &path, MIGRATION_MEMBER_LIMIT)?
            != beginning[index]
        {
            return Err(state_error(
                &path,
                "migration member changed during reconciliation",
            ));
        }
        let sequence = NEXT_ATOMIC_WRITE_ID.fetch_add(1, Ordering::Relaxed);
        let temporary = format!("{name}.migration-stage-{}-{sequence}", std::process::id());
        replace_cap_staged(ai, name, &path, &target[index], (ai, &temporary), |_| {
            custody()?;
            read_approved_migration_intent(migrations, &migrations_path, &pending)?;
            if read_cap_file_nofollow_bounded(ai, name, &path, MIGRATION_MEMBER_LIMIT)?
                != beginning[index]
            {
                return Err(state_error(
                    &path,
                    "migration member changed before replacement",
                ));
            }
            Ok(())
        })?;
        after_publication(index + 1)?;
    }
    if read_migration_members(ai, &ai_path)? != target
        || preserved_evidence_digest(root)? != pending.preserved_evidence_digest
    {
        return Err(state_error(
            &marker,
            "final migration members or retained evidence differ",
        ));
    }
    let receipt_bytes = if let Some(bytes) = prior_receipt {
        bytes
    } else {
        let bytes = serde_json::to_vec_pretty(&expected)
            .map_err(|error| state_error(&receipt_path, error.to_string()))?;
        custody()?;
        write_cap_immutable(migrations, &receipt_name, &receipt_path, &bytes)?;
        after_publication(4)?;
        bytes
    };
    let recorded_pending = read_optional_cap_file_nofollow_bounded(
        migrations,
        REPOSITORY_MIGRATION_PENDING_FILENAME,
        &marker,
        MIGRATION_RECORD_LIMIT,
    )?;
    let recorded_receipt = read_optional_cap_file_nofollow_bounded(
        migrations,
        &receipt_name,
        &receipt_path,
        MIGRATION_RECORD_LIMIT,
    )?;
    read_approved_migration_intent(migrations, &migrations_path, &pending)?;
    if !may_finish_migration!(
        recorded_pending.as_deref(),
        pending_bytes.as_slice(),
        recorded_receipt.as_deref(),
        receipt_bytes.as_slice(),
        |left: &[u8], right: &[u8]| left == right
    ) {
        return Err(state_error(&marker, PENDING_HELP));
    }
    custody()?;
    migrations
        .remove_file(REPOSITORY_MIGRATION_PENDING_FILENAME)
        .map_err(|source| ObserverError::Read {
            path: marker.clone(),
            source,
        })?;
    sync_cap_directory(migrations, &marker)?;
    Ok(expected)
}

pub(super) fn migration_stage(
    root: &Path,
    pending: &PendingMigration,
) -> Result<String, ObserverError> {
    let pinned = PinnedRoot::open(root)?;
    let ai_path = root.join(".ai");
    let ai = open_cap_directory_nofollow_strict(&pinned.directory()?, ".ai", &ai_path)?;
    let migrations_path = ai_path.join("migrations");
    let migrations = open_cap_directory_nofollow_strict(&ai, "migrations", &migrations_path)?;
    require_migration_custody(
        &pinned,
        &ai_path,
        &ai,
        &migrations_path,
        &migrations,
        pending,
    )?;
    read_approved_migration_intent(&migrations, &migrations_path, pending)?;
    let original = pending.original_members.clone().map(String::into_bytes);
    let current = read_migration_members(&ai, &ai_path)?;
    let target = derive_migration_members(
        &ai_path,
        original.each_ref().map(Vec::as_slice),
        &pending.repository_id,
        pending.from_schema,
        pending.to_schema,
    )?
    .0;
    if member_bundle_digest(&original) != pending.before_digest
        || member_bundle_digest(&target) != pending.after_digest
        || preserved_evidence_digest(root)? != pending.preserved_evidence_digest
    {
        return Err(state_error(
            &ai_path,
            "recorded plan or retained evidence differs",
        ));
    }
    let prefix = observed_prefix(&ai_path, &current, &original, &target)?;
    Ok(format!(
        "observed {prefix}/3 exact protocol members published; completion not yet confirmed"
    ))
}

fn observed_prefix(
    ai_path: &Path,
    current: &[Vec<u8>; 3],
    beginning: &[Vec<u8>; 3],
    target: &[Vec<u8>; 3],
) -> Result<usize, ObserverError> {
    let mut next = 0;
    for index in 0..PROTOCOL_FILES.len() {
        next = migration_prefix_step!(
            next,
            index,
            current[index].as_slice(),
            beginning[index].as_slice(),
            target[index].as_slice(),
            |left: &[u8], right: &[u8]| left == right
        )
        .ok_or_else(|| {
            state_error(
                &ai_path.join(PROTOCOL_FILES[index]),
                "migration member diverged from the exact recorded publication prefix; preserve it without overwriting",
            )
        })?;
    }
    Ok(next)
}
