use super::*;
#[path = "migration_completion_rule.rs"]
mod migration_completion_rule;
use migration_completion_rule::may_finish_migration;

use crate::evidence_store::{
    open_optional_cap_directory_nofollow, read_optional_cap_file_nofollow_bounded,
    replace_cap_staged, sync_cap_directory, write_cap_immutable,
};
use crate::legacy_closeout_source::{PinnedRoot, directory_identity};
use cockpit_protocol::REPOSITORY_MIGRATION_PENDING_FILENAME;

const PROTOCOL_FILES: [&str; 3] = ["cockpit.toml", "project.json", "agent-interface.json"];
const MIGRATION_RECORD_LIMIT: u64 = 1024 * 1024;
const MIGRATION_INTENT_ONLY_CUT: usize = 5;
const MIGRATION_MEMBER_LIMIT: u64 = 256 * 1024;
const PENDING_HELP: &str = "repository migration is incomplete; keep this checkout quiescent, preserve the recorded intent and protocol/evidence files; the current Runtime resumes an exact supported transaction on its next managed attach, start, or migration apply; divergent or unsupported inputs remain protected; generic rollback is not supported";

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PendingMigration {
    schema_version: u32,
    migration_id: String,
    repository_id: String,
    runtime_version: String,
    runtime_digest: Digest,
    from_schema: u32,
    to_schema: u32,
    before_digest: Digest,
    after_digest: Digest,
    original_members: [String; 3],
    checkout_identity: [u64; 2],
    migration_directory_identity: [u64; 2],
    preserved_evidence_digest: Digest,
}

fn state_error(path: &Path, message: impl Into<String>) -> ObserverError {
    ObserverError::State {
        path: path.into(),
        message: message.into(),
    }
}

fn pending_path(root: &Path) -> PathBuf {
    root.join(".ai")
        .join("migrations")
        .join(REPOSITORY_MIGRATION_PENDING_FILENAME)
}

fn observed_pending(root: &Path) -> Result<Option<PendingMigration>, ObserverError> {
    let directory = LinkedAttachmentDirectory::open(root)?;
    let Some(ai) = directory.ai()? else {
        return Ok(None);
    };
    let migrations_path = root.join(".ai/migrations");
    let Some(migrations) =
        open_optional_cap_directory_nofollow(&ai, "migrations", &migrations_path)?
    else {
        return Ok(None);
    };
    let path = pending_path(root);
    let Some(bytes) = read_optional_cap_file_nofollow_bounded(
        &migrations,
        REPOSITORY_MIGRATION_PENDING_FILENAME,
        &path,
        MIGRATION_RECORD_LIMIT,
    )?
    else {
        return Ok(None);
    };
    let pending: PendingMigration = serde_json::from_slice(&bytes).map_err(|_| {
        state_error(
            &path,
            "unsupported or unreadable recorded migration plan; preserve its original files",
        )
    })?;
    if pending.schema_version != 2
        || pending.from_schema.checked_add(1) != Some(pending.to_schema)
        || pending.repository_id.parse::<Digest>().is_err()
    {
        return Err(state_error(&path, PENDING_HELP));
    }
    directory.pinned.require_current()?;
    Ok(Some(pending))
}

fn require_quiescent_checkout(root: &Path, ai: &Dir) -> Result<(), ObserverError> {
    let observe = || {
        let repository = cockpit_git::GitRepository::discover(root)?;
        repository.registered_worktree_paths_bounded(256 * 1024)
    };
    let paths = cockpit_git::with_observation_deadline(
        std::time::Instant::now() + std::time::Duration::from_secs(3),
        observe,
    )
    .map_err(|error| {
        state_error(
            root,
            format!("cannot establish quiescent migration checkout: {error}"),
        )
    })?;
    let single = paths.len() == 1 && fs::canonicalize(&paths[0]).is_ok_and(|path| path == root);
    if !single {
        return Err(state_error(
            root,
            "migration requires a single, independently quiesced checkout; linked or unknown checkout custody must be resolved first",
        ));
    }
    let work_items =
        open_cap_directory_nofollow_strict(ai, "work-items", &root.join(".ai/work-items"))?;
    let active_path = root.join(".ai/work-items/active");
    let active = open_cap_directory_nofollow_strict(&work_items, "active", &active_path)?;
    let read_error = |source| ObserverError::Read {
        path: active_path.clone(),
        source,
    };
    for entry in active.entries().map_err(read_error)? {
        let entry = entry.map_err(read_error)?;
        let name = entry.file_name();
        if name == ".cockpit-transactions" {
            let directory = open_cap_directory_nofollow_strict(
                &active,
                ".cockpit-transactions",
                &active_path.join(&name),
            )?;
            let mut only_initialized = true;
            for row in directory.entries().map_err(read_error)? {
                let row = row.map_err(read_error)?;
                if row.file_name() != ".gitignore"
                    || !row.file_type().map_err(read_error)?.is_file()
                {
                    only_initialized = false;
                    break;
                }
            }
            if only_initialized {
                continue;
            }
        }
        return Err(state_error(
            &active_path.join(name),
            "migration refuses active or unconfirmed work; finish current Work Items and stop all Runtime sessions for this checkout before retrying",
        ));
    }
    Ok(())
}

fn migration_root(root: &Path) -> Result<PathBuf, ObserverError> {
    fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })
}

fn migration_inputs(
    root: &Path,
) -> Result<
    (
        RepositoryConfig,
        AttachedProfile,
        AgentInterfaceManifest,
        Vec<u8>,
    ),
    ObserverError,
> {
    let ai = root.join(".ai");
    let config_path = ai.join("cockpit.toml");
    let project_path = ai.join("project.json");
    let manifest_path = ai.join("agent-interface.json");
    let config_bytes =
        read_governance_bytes(&config_path).map_err(|source| ObserverError::Read {
            path: config_path.clone(),
            source,
        })?;
    let config: RepositoryConfig =
        toml::from_slice(&config_bytes).map_err(|error| ObserverError::State {
            path: config_path.clone(),
            message: error.to_string(),
        })?;
    validate_protocol_version(config.protocol_version).map_err(|error| ObserverError::State {
        path: config_path.clone(),
        message: error.to_string(),
    })?;
    let project_bytes =
        read_governance_bytes(&project_path).map_err(|source| ObserverError::Read {
            path: project_path.clone(),
            source,
        })?;
    let profile: AttachedProfile =
        serde_json::from_slice(&project_bytes).map_err(|error| ObserverError::State {
            path: project_path.clone(),
            message: error.to_string(),
        })?;
    let manifest_bytes =
        read_governance_bytes(&manifest_path).map_err(|source| ObserverError::Read {
            path: manifest_path.clone(),
            source,
        })?;
    let manifest: AgentInterfaceManifest =
        serde_json::from_slice(&manifest_bytes).map_err(|error| ObserverError::State {
            path: manifest_path.clone(),
            message: error.to_string(),
        })?;
    if config.repository_id != profile.repository_id
        || config.repository_id != manifest.repository_id
        || config.repository_schema_version != profile.repository_schema_version
        || config.repository_schema_version != manifest.repository_schema_version
    {
        return Err(ObserverError::State {
            path: config_path,
            message: "repository identity or schema versions disagree across protocol files".into(),
        });
    }
    let mut before = config_bytes;
    before.push(0);
    before.extend_from_slice(&project_bytes);
    before.push(0);
    before.extend_from_slice(&manifest_bytes);
    Ok((config, profile, manifest, before))
}

const MIGRATION_PRESERVED_PATHS: [&str; 4] = [
    ".ai/evidence",
    ".ai/decisions",
    ".ai/knowledge",
    ".ai/work-items/archive",
];

fn open_preserved_directory(
    pinned: &PinnedRoot,
    root: &Path,
    relative: &Path,
) -> Result<Option<Dir>, ObserverError> {
    let mut directory = pinned.directory()?;
    let mut path = root.to_path_buf();
    for component in relative.components() {
        let std::path::Component::Normal(name) = component else {
            return Err(state_error(&path, "invalid preserved evidence path"));
        };
        let name = name
            .to_str()
            .ok_or_else(|| state_error(&path, "non-UTF-8 historical evidence directory"))?;
        path.push(name);
        let Some(child) = open_optional_cap_directory_nofollow(&directory, name, &path)? else {
            return Ok(None);
        };
        directory = child;
    }
    Ok(Some(directory))
}

fn collect_preserved_files(
    directory: &Dir,
    root: &Path,
    relative: &Path,
    files: &mut Vec<PathBuf>,
) -> Result<(), ObserverError> {
    let display = root.join(relative);
    let read_error = |source| ObserverError::Read {
        path: display.clone(),
        source,
    };
    for entry in directory.entries().map_err(read_error)? {
        let entry = entry.map_err(read_error)?;
        let name = entry.file_name();
        let path = relative.join(&name);
        let mode = entry.file_type().map_err(read_error)?;
        if mode.is_dir() {
            let name = name.to_str().ok_or_else(|| {
                state_error(&root.join(&path), "non-UTF-8 historical evidence directory")
            })?;
            let child = open_cap_directory_nofollow_strict(directory, name, &root.join(&path))?;
            collect_preserved_files(&child, root, &path, files)?;
        } else if mode.is_file() {
            files.push(path);
        } else {
            return Err(state_error(
                &root.join(path),
                "migration preservation requires regular historical evidence without symbolic links",
            ));
        }
    }
    Ok(())
}

fn preserved_evidence_digest(root: &Path) -> Result<Digest, ObserverError> {
    use sha2::{Digest as _, Sha256};
    let root = migration_root(root)?;
    let pinned = PinnedRoot::open(&root)?;
    let mut files = Vec::new();
    for relative in MIGRATION_PRESERVED_PATHS.map(Path::new) {
        if let Some(directory) = open_preserved_directory(&pinned, &root, relative)? {
            collect_preserved_files(&directory, &root, relative, &mut files)?;
        }
    }
    files.sort();
    let mut digest = Sha256::new();
    let mut budget = 256 * 1024 * 1024u64;
    for relative in files {
        let display = root.join(&relative);
        let (Some(parent), Some(name)) = (
            relative.parent(),
            relative.file_name().and_then(std::ffi::OsStr::to_str),
        ) else {
            return Err(state_error(
                &display,
                "invalid preserved evidence file identity",
            ));
        };
        let directory = open_preserved_directory(&pinned, &root, parent)?.ok_or_else(|| {
            state_error(&display, "historical evidence changed during observation")
        })?;
        let bytes = crate::legacy_closeout_source::read_regular_cap_bounded(
            &directory, name, &display, budget,
        )?;
        budget -= bytes.len() as u64;
        digest.update(relative.to_string_lossy().as_bytes());
        digest.update([0]);
        digest.update(&bytes);
        digest.update([0]);
    }
    pinned.require_current()?;
    format!("sha256:{:x}", digest.finalize())
        .parse::<Digest>()
        .map_err(|_| state_error(&root, "invalid preserved evidence digest"))
}

impl RepositoryCompatibility {
    pub fn managed_entry_rejection(&self) -> Option<String> {
        match self.state.as_str() {
            "COMPATIBLE" => None,
            "MIGRATION_PENDING" => Some(self.safe_actions.join("; ")),
            _ => Some(format!(
                "repository compatibility is {}; run ai-cockpit migrate plan --repo <repository> and apply the reviewed migration before continuing",
                self.state
            )),
        }
    }
}

pub fn compatibility_report_for_managed_entry(
    root: &Path,
    runtime: &RuntimeContext,
) -> Result<Option<RepositoryCompatibility>, ObserverError> {
    let ai = root.join(".ai");
    if !PROTOCOL_FILES.iter().all(|name| ai.join(name).is_file()) {
        match fs::symlink_metadata(&ai) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(source) => return Err(ObserverError::Read { path: ai, source }),
            Ok(_) if observed_pending(&migration_root(root)?)?.is_none() => return Ok(None),
            Ok(_) => {}
        }
    }
    compatibility_report(root, runtime).map(Some)
}

pub fn pending_repository_migration(
    root: &Path,
    runtime: &RuntimeContext,
) -> Result<Option<RepositoryCompatibility>, ObserverError> {
    let root = migration_root(root)?;
    let pending = match observed_pending(&root)? {
        Some(pending) => pending,
        None => return Ok(None),
    };
    Ok(Some(RepositoryCompatibility {
        runtime_version: runtime.runtime_version.clone(),
        runtime_digest: runtime.runtime_digest.clone(),
        protocol_version: cockpit_protocol::PROTOCOL_VERSION,
        repository_schema_version: pending.from_schema,
        required_repository_schema_version: cockpit_protocol::REPOSITORY_SCHEMA_VERSION,
        state: "MIGRATION_PENDING".into(),
        safe_actions: vec![
            migration_forward::migration_stage(&root, &pending).unwrap_or_else(|error| {
                format!("migration needs protected reconciliation: {error}")
            }),
            PENDING_HELP.into(),
        ],
    }))
}

pub fn compatibility_report(
    root: &Path,
    runtime: &RuntimeContext,
) -> Result<RepositoryCompatibility, ObserverError> {
    let root = migration_root(root)?;
    if let Some(pending) = pending_repository_migration(&root, runtime)? {
        return Ok(pending);
    }
    let (config, _, _, _) = migration_inputs(&root)?;
    let (state, safe_actions) =
        if config.repository_schema_version == cockpit_protocol::REPOSITORY_SCHEMA_VERSION {
            ("COMPATIBLE", Vec::new())
        } else if config.repository_schema_version < cockpit_protocol::REPOSITORY_SCHEMA_VERSION {
            (
                "MIGRATION_REQUIRED",
                vec![
                    "ai-cockpit migrate plan --repo <repository>".into(),
                    "ai-cockpit migrate apply --repo <repository> --approved".into(),
                ],
            )
        } else {
            (
                "INCOMPATIBLE",
                vec!["install a Runtime that supports this repository schema".into()],
            )
        };
    Ok(RepositoryCompatibility {
        runtime_version: runtime.runtime_version.clone(),
        runtime_digest: runtime.runtime_digest.clone(),
        protocol_version: config.protocol_version,
        repository_schema_version: config.repository_schema_version,
        required_repository_schema_version: cockpit_protocol::REPOSITORY_SCHEMA_VERSION,
        state: state.into(),
        safe_actions,
    })
}

pub fn migration_plan(root: &Path) -> Result<MigrationPlan, ObserverError> {
    migration_plan_with_runtime(root, None)
}

pub fn migration_plan_with_runtime(
    root: &Path,
    runtime: Option<&RuntimeContext>,
) -> Result<MigrationPlan, ObserverError> {
    let root = migration_root(root)?;
    if observed_pending(&root)?.is_some() {
        return Err(state_error(&pending_path(&root), PENDING_HELP));
    }
    let (config, _, _, _) = migration_inputs(&root)?;
    let target = cockpit_protocol::REPOSITORY_SCHEMA_VERSION;
    let (state, migration_type, planned_changes, steps) =
        if config.repository_schema_version == target {
            ("COMPATIBLE", "none", Vec::new(), Vec::new())
        } else if config.repository_schema_version < target {
            let steps = repository_schema_migration_chain(config.repository_schema_version, target)
                .map_err(|error| ObserverError::State {
                    path: root.join(".ai/cockpit.toml"),
                    message: error.to_string(),
                })?;
            let mut planned_changes = vec![
                ".ai/cockpit.toml".into(),
                ".ai/project.json".into(),
                ".ai/agent-interface.json".into(),
            ];
            planned_changes.extend(steps.iter().map(|step| {
                format!(
                    ".ai/migrations/<timestamp>-schema-{}-to-{}.json",
                    step.from_schema, step.to_schema
                )
            }));
            (
                "MIGRATION_REQUIRED",
                "adjacent_chain",
                planned_changes,
                steps,
            )
        } else {
            ("INCOMPATIBLE", "unsupported", Vec::new(), Vec::new())
        };
    let historical_finalization = historical_finalization_inventory(&root, runtime)?;
    Ok(MigrationPlan {
        state: state.into(),
        current_schema: config.repository_schema_version,
        target_schema: target,
        migration_type: migration_type.into(),
        planned_changes,
        unchanged: vec![
            ".ai/work-items/archive".into(),
            ".ai/evidence".into(),
            ".ai/decisions".into(),
            ".ai/knowledge".into(),
            "historical Work Item records".into(),
        ],
        human_approval_required: state == "MIGRATION_REQUIRED",
        steps,
        historical_finalization,
    })
}

pub fn apply_migration(
    root: &Path,
    runtime: &RuntimeContext,
) -> Result<MigrationReceipt, ObserverError> {
    apply_migration_with_publication(root, runtime, |_| Ok(()))
}

fn apply_migration_with_publication(
    root: &Path,
    runtime: &RuntimeContext,
    mut after_publication: impl FnMut(usize) -> Result<(), ObserverError>,
) -> Result<MigrationReceipt, ObserverError> {
    let root = migration_root(root)?;
    if let Some(receipt) = resume_migration(&root, runtime, &mut after_publication)? {
        return Ok(receipt);
    }
    let (config, _, _, _) = migration_inputs(&root)?;
    let target = cockpit_protocol::REPOSITORY_SCHEMA_VERSION;
    if config.repository_schema_version >= target {
        return Err(ObserverError::State {
            path: root.join(".ai/cockpit.toml"),
            message: "repository is already migrated or uses an unsupported future schema".into(),
        });
    }
    let pinned = PinnedRoot::open(&root)?;
    let ai_path = root.join(".ai");
    let ai = open_cap_directory_nofollow_strict(&pinned.directory()?, ".ai", &ai_path)?;
    require_quiescent_checkout(&root, &ai)?;
    let repository_id = config.repository_id.clone();
    repository_id.parse::<Digest>().map_err(|_| {
        state_error(
            &ai_path,
            "cannot bind migration to an invalid repository identity",
        )
    })?;
    let original = read_migration_members(&ai, &ai_path)?;
    let [config_bytes, project_bytes, manifest_bytes] = original.clone();
    let original_members = [config_bytes, project_bytes, manifest_bytes]
        .map(|bytes| {
            String::from_utf8(bytes).map_err(|_| {
                state_error(&ai_path, "migration supports UTF-8 protocol members only")
            })
        })
        .into_iter()
        .collect::<Result<Vec<_>, _>>()?
        .try_into()
        .map_err(|_| state_error(&ai_path, "migration inventory is incomplete"))?;
    let from_schema = config.repository_schema_version;
    let to_schema = from_schema
        .checked_add(1)
        .ok_or_else(|| state_error(&ai_path, "invalid migration schema"))?;
    let prepared = derive_migration_members(
        &ai_path,
        original.each_ref().map(Vec::as_slice),
        &repository_id,
        from_schema,
        to_schema,
    )?
    .0;
    let migrations_path = ai_path.join("migrations");
    let migrations = create_and_open_cap_directory(&ai, "migrations", &migrations_path)?;
    sync_cap_directory(&ai, &migrations_path)?;
    let _lock = lock_migration(&migrations, &migrations_path)?;
    if observed_pending(&root)?.is_some() {
        drop(_lock);
        return resume_migration(&root, runtime, &mut after_publication)?.ok_or_else(|| {
            state_error(
                &ai_path,
                "migration changed during admission; reobserve compatibility",
            )
        });
    }
    require_quiescent_checkout(&root, &ai)?;
    let pending = PendingMigration {
        schema_version: 2,
        migration_id: format!(
            "schema-{from_schema}-to-{to_schema}-{}",
            now().replace([':', '.'], "-")
        ),
        repository_id,
        runtime_version: runtime.runtime_version.clone(),
        runtime_digest: runtime.runtime_digest.clone(),
        from_schema,
        to_schema,
        before_digest: member_bundle_digest(&original),
        after_digest: member_bundle_digest(&prepared),
        original_members,
        checkout_identity: directory_identity(&ai_path, &ai)?,
        migration_directory_identity: directory_identity(&migrations_path, &migrations)?,
        preserved_evidence_digest: preserved_evidence_digest(&root)?,
    };
    let pending_path = pending_path(&root);
    let pending_bytes = serde_json::to_vec_pretty(&pending)
        .map_err(|error| state_error(&pending_path, error.to_string()))?;
    if pending_bytes.len() as u64 > MIGRATION_RECORD_LIMIT {
        return Err(state_error(
            &pending_path,
            "migration record exceeds its supported size",
        ));
    }
    require_migration_custody(
        &pinned,
        &ai_path,
        &ai,
        &migrations_path,
        &migrations,
        &pending,
    )?;
    if read_migration_members(&ai, &ai_path)? != original {
        return Err(state_error(
            &ai_path,
            "migration input changed before publication",
        ));
    }
    let (intent_name, intent_path) =
        migration_forward::migration_intent_path(&migrations_path, &pending)?;
    if write_cap_immutable(&migrations, &intent_name, &intent_path, &pending_bytes)? != 0 {
        return Err(state_error(
            &intent_path,
            "migration approval identity is already in use",
        ));
    }
    after_publication(MIGRATION_INTENT_ONLY_CUT)?;
    require_migration_custody(
        &pinned,
        &ai_path,
        &ai,
        &migrations_path,
        &migrations,
        &pending,
    )?;
    if write_cap_immutable(
        &migrations,
        REPOSITORY_MIGRATION_PENDING_FILENAME,
        &pending_path,
        &pending_bytes,
    )? != 0
    {
        return Err(state_error(&pending_path, PENDING_HELP));
    }
    after_publication(0)?;
    finish_migration(
        MigrationExecution {
            root: &root,
            pinned: &pinned,
            ai: &ai,
            migrations: &migrations,
            pending,
        },
        runtime,
        &mut after_publication,
    )
}

#[path = "migration_forward.rs"]
mod migration_forward;
pub use migration_forward::resume_pending_migration;
use migration_forward::{
    MigrationExecution, derive_migration_members, finish_migration, lock_migration,
    member_bundle_digest, read_migration_members, require_migration_custody, resume_migration,
};

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> tempfile::TempDir {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path();
        let result = std::process::Command::new("git")
            .current_dir(root)
            .args(["init", "-q", "-b", "main"])
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
        attach(root).unwrap();
        let ai = root.join(".ai");
        let config = ai.join("cockpit.toml");
        let original = fs::read_to_string(&config).unwrap();
        fs::write(
            &config,
            original
                .lines()
                .filter(|line| !line.starts_with("repository_schema_version"))
                .collect::<Vec<_>>()
                .join("\n")
                + "\n",
        )
        .unwrap();
        for filename in ["project.json", "agent-interface.json"] {
            let path = ai.join(filename);
            let mut json: serde_json::Value =
                serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
            json.as_object_mut()
                .unwrap()
                .remove("repositorySchemaVersion");
            fs::write(&path, serde_json::to_vec_pretty(&json).unwrap()).unwrap();
        }
        fixture
    }

    fn runtime(version: &str) -> RuntimeContext {
        RuntimeContext {
            runtime_version: version.into(),
            runtime_digest: Digest::sha256_bytes(version.as_bytes()),
            protocol_version: cockpit_protocol::PROTOCOL_VERSION,
        }
    }

    #[test]
    fn migration_publication_cutpoints_never_report_compatible_without_terminal_confirmation() {
        let original = runtime("2.0.0");
        let replacement = runtime("2.0.1");
        for cut in 0..=4 {
            let fixture = fixture();
            let root = fixture.path();
            let history = root.join(".ai/evidence/retained.json");
            fs::write(&history, b"unchanged historical payload").unwrap();
            let failure = apply_migration_with_publication(root, &original, |step| {
                if cut == step {
                    Err(state_error(
                        root,
                        "synthetic migration publication interruption",
                    ))
                } else {
                    Ok(())
                }
            })
            .unwrap_err();
            assert!(
                failure
                    .to_string()
                    .contains("synthetic migration publication interruption"),
                "{failure}"
            );
            let marker = pending_path(root);
            let journal = fs::read(&marker).unwrap();
            assert_eq!(
                compatibility_report(root, &replacement).unwrap().state,
                "MIGRATION_PENDING"
            );
            assert_eq!(journal, fs::read(&marker).unwrap());
            if cut < 3 {
                let failed = resume_migration(root, &replacement, &mut |step| {
                    if step == cut + 1 {
                        Err(state_error(root, "synthetic recovery interruption"))
                    } else {
                        Ok(())
                    }
                })
                .unwrap_err();
                assert!(
                    failed
                        .to_string()
                        .contains("synthetic recovery interruption"),
                    "{failed}"
                );
                assert_eq!(
                    compatibility_report(root, &replacement).unwrap().state,
                    "MIGRATION_PENDING"
                );
                assert_eq!(journal, fs::read(&marker).unwrap());
            }
            let receipt = resume_pending_migration(root, &replacement)
                .unwrap()
                .unwrap();
            assert_eq!(receipt.result, "completed");
            assert_eq!(
                receipt.runtime_digest,
                if cut == 4 {
                    original.runtime_digest.clone()
                } else {
                    replacement.runtime_digest.clone()
                }
            );
            assert_eq!(
                compatibility_report(root, &replacement).unwrap().state,
                "COMPATIBLE"
            );
            assert!(!marker.exists());
            assert_eq!(
                fs::read(
                    root.join(".ai/migrations")
                        .join(format!("{}.intent", receipt.migration_id))
                )
                .unwrap(),
                journal
            );
            assert_eq!(fs::read(history).unwrap(), b"unchanged historical payload");
            assert!(
                resume_pending_migration(root, &replacement)
                    .unwrap()
                    .is_none()
            );
            assert_eq!(
                fs::read_dir(root.join(".ai/migrations"))
                    .unwrap()
                    .filter_map(Result::ok)
                    .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "json"))
                    .count(),
                1
            );
        }
    }

    #[test]
    fn migration_recovery_requires_the_original_approved_intent_and_published_pointer() {
        let original = runtime("2.0.0");
        let replacement = runtime("2.0.1");
        for scenario in ["intent_only", "missing_intent", "different_intent"] {
            let fixture = fixture();
            let root = fixture.path();
            let requested_cut = if scenario == "intent_only" {
                MIGRATION_INTENT_ONLY_CUT
            } else {
                0
            };
            let original_members =
                PROTOCOL_FILES.map(|name| fs::read(root.join(".ai").join(name)).unwrap());
            assert!(
                apply_migration_with_publication(root, &original, |cut| {
                    if cut == requested_cut {
                        Err(state_error(root, "synthetic interruption"))
                    } else {
                        Ok(())
                    }
                })
                .unwrap_err()
                .to_string()
                .contains("synthetic interruption")
            );
            let marker = pending_path(root);
            let directory = marker.parent().unwrap();
            let intent = fs::read_dir(directory)
                .unwrap()
                .filter_map(Result::ok)
                .map(|entry| entry.path())
                .find(|path| {
                    path.extension()
                        .is_some_and(|extension| extension == "intent")
                })
                .unwrap();
            let original_intent = fs::read(&intent).unwrap();
            if scenario == "intent_only" {
                assert!(
                    resume_pending_migration(root, &replacement)
                        .unwrap()
                        .is_none()
                );
                assert!(!marker.exists());
                assert_eq!(fs::read(&intent).unwrap(), original_intent);
                assert_eq!(
                    compatibility_report(root, &replacement).unwrap().state,
                    "MIGRATION_REQUIRED"
                );
            } else {
                let pointer = fs::read(&marker).unwrap();
                assert_eq!(pointer, original_intent);
                let expected = if scenario == "missing_intent" {
                    fs::remove_file(&intent).unwrap();
                    None
                } else {
                    let foreign = b"synthetic independently owned intent".to_vec();
                    fs::write(&intent, &foreign).unwrap();
                    Some(foreign)
                };
                let before = fs::read_dir(directory).unwrap().count();
                assert!(
                    resume_pending_migration(root, &replacement)
                        .unwrap_err()
                        .to_string()
                        .contains("original approved intent is missing or does not match")
                );
                assert_eq!(fs::read(&marker).unwrap(), pointer);
                assert_eq!(fs::read(&intent).ok(), expected);
                assert_eq!(fs::read_dir(directory).unwrap().count(), before);
            }
            assert_eq!(
                PROTOCOL_FILES.map(|name| fs::read(root.join(".ai").join(name)).unwrap()),
                original_members
            );
        }
    }

    #[test]
    fn migration_forward_refuses_unowned_historical_directory_without_publishing() {
        let fixture = fixture();
        let root = fixture.path();
        let original = runtime("2.0.0");
        let replacement = runtime("2.0.1");
        assert!(
            apply_migration_with_publication(root, &original, |cut| {
                if cut == 0 {
                    Err(state_error(root, "synthetic interruption"))
                } else {
                    Ok(())
                }
            })
            .unwrap_err()
            .to_string()
            .contains("synthetic interruption")
        );
        let marker = pending_path(root);
        let original_intent = fs::read(&marker).unwrap();
        let before = PROTOCOL_FILES.map(|name| fs::read(root.join(".ai").join(name)).unwrap());
        let evidence = root.join(".ai/evidence");
        let retained = root.join("synthetic-retained-evidence");
        fs::rename(&evidence, &retained).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&retained, &evidence).unwrap();
        #[cfg(not(unix))]
        fs::write(&evidence, b"synthetic non-directory").unwrap();
        let error = resume_pending_migration(root, &replacement)
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("receipt store directory rejected"),
            "{error}"
        );
        assert_eq!(fs::read(marker).unwrap(), original_intent);
        assert_eq!(
            PROTOCOL_FILES.map(|name| fs::read(root.join(".ai").join(name)).unwrap()),
            before
        );
        #[cfg(unix)]
        assert!(fs::symlink_metadata(evidence).unwrap().is_symlink());
        #[cfg(not(unix))]
        assert_eq!(fs::read(evidence).unwrap(), b"synthetic non-directory");
    }

    #[test]
    fn incomplete_protocol_cannot_hide_an_approved_migration_from_managed_entry() {
        let fixture = fixture();
        let root = fixture.path();
        let runtime = runtime("2.0.0");
        assert!(
            apply_migration_with_publication(root, &runtime, |cut| {
                if cut == 0 {
                    Err(state_error(root, "synthetic interruption"))
                } else {
                    Ok(())
                }
            })
            .unwrap_err()
            .to_string()
            .contains("synthetic interruption")
        );
        fs::remove_file(root.join(".ai/project.json")).unwrap();
        let pending = pending_path(root);
        let intent = fs::read(&pending).unwrap();
        let report = compatibility_report_for_managed_entry(root, &runtime)
            .unwrap()
            .unwrap();
        assert_eq!(report.state, "MIGRATION_PENDING");
        assert!(report.safe_actions[0].contains("protected reconciliation"));
        assert_eq!(fs::read(pending).unwrap(), intent);
        assert!(!root.join(".ai/project.json").exists());
    }

    #[test]
    fn migration_forward_rejects_unknown_plans_and_external_member_divergence() {
        let original = runtime("2.0.0");
        let replacement = runtime("2.0.1");
        for unsupported in [false, true] {
            let fixture = fixture();
            let root = fixture.path();
            let _ = apply_migration_with_publication(root, &original, |step| {
                if step == 1 {
                    Err(state_error(root, "synthetic interruption"))
                } else {
                    Ok(())
                }
            })
            .unwrap_err();
            let marker = pending_path(root);
            if unsupported {
                let mut journal: serde_json::Value =
                    serde_json::from_slice(&fs::read(&marker).unwrap()).unwrap();
                journal["schemaVersion"] = 999.into();
                fs::write(&marker, serde_json::to_vec_pretty(&journal).unwrap()).unwrap();
            } else {
                fs::write(
                    root.join(".ai/project.json"),
                    br#"{"externalOwnerChange":true}"#,
                )
                .unwrap();
            }
            let before = PROTOCOL_FILES.map(|name| fs::read(root.join(".ai").join(name)).unwrap());
            let journal = fs::read(&marker).unwrap();
            let error = resume_pending_migration(root, &replacement)
                .unwrap_err()
                .to_string();
            if unsupported {
                assert!(error.contains("incomplete"), "{error}");
            } else {
                assert!(error.contains("migration member diverged"), "{error}");
            }
            assert_eq!(fs::read(marker).unwrap(), journal);
            assert_eq!(
                before,
                PROTOCOL_FILES.map(|name| fs::read(root.join(".ai").join(name)).unwrap())
            );
        }
    }
}
