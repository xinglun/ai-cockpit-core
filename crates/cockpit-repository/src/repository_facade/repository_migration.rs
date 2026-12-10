use super::*;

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

fn collect_preserved_files(
    directory: &Path,
    files: &mut Vec<PathBuf>,
) -> Result<(), ObserverError> {
    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(source) => {
            return Err(ObserverError::Read {
                path: directory.to_path_buf(),
                source,
            });
        }
    };
    for entry in entries {
        let entry = entry.map_err(|source| ObserverError::Read {
            path: directory.to_path_buf(),
            source,
        })?;
        let path = entry.path();
        let metadata = fs::symlink_metadata(&path).map_err(|source| ObserverError::Read {
            path: path.clone(),
            source,
        })?;
        if metadata.file_type().is_symlink() {
            return Err(ObserverError::State {
                path,
                message: "migration preservation refuses symlinked historical evidence".into(),
            });
        }
        if metadata.is_dir() {
            collect_preserved_files(&path, files)?;
        } else if metadata.is_file() {
            files.push(path);
        }
    }
    Ok(())
}

fn preserved_evidence_digest(root: &Path) -> Result<Digest, ObserverError> {
    let root = migration_root(root)?;
    let mut files = Vec::new();
    for relative in MIGRATION_PRESERVED_PATHS {
        collect_preserved_files(&root.join(relative), &mut files)?;
    }
    files.sort();
    let mut bytes = Vec::new();
    for path in files {
        let relative = path.strip_prefix(&root).map_err(|_| ObserverError::State {
            path: path.clone(),
            message: "historical evidence path escaped repository root".into(),
        })?;
        bytes.extend_from_slice(relative.to_string_lossy().as_bytes());
        bytes.push(0);
        bytes.extend_from_slice(&read_governance_bytes(&path).map_err(|source| {
            ObserverError::Read {
                path: path.clone(),
                source,
            }
        })?);
        bytes.push(0);
    }
    Ok(Digest::sha256_bytes(&bytes))
}

pub fn compatibility_report(
    root: &Path,
    runtime: &RuntimeContext,
) -> Result<RepositoryCompatibility, ObserverError> {
    let root = migration_root(root)?;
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
    let root = migration_root(root)?;
    let (config, mut profile, mut manifest, before) = migration_inputs(&root)?;
    let target = cockpit_protocol::REPOSITORY_SCHEMA_VERSION;
    if config.repository_schema_version >= target {
        return Err(ObserverError::State {
            path: root.join(".ai/cockpit.toml"),
            message: "repository is already migrated or uses an unsupported future schema".into(),
        });
    }
    let from_schema = config.repository_schema_version;
    let chain = repository_schema_migration_chain(from_schema, target).map_err(|error| {
        ObserverError::State {
            path: root.join(".ai/cockpit.toml"),
            message: error.to_string(),
        }
    })?;
    let step = chain.first().cloned().ok_or_else(|| ObserverError::State {
        path: root.join(".ai/cockpit.toml"),
        message: "migration chain has no next step".into(),
    })?;
    if step.from_schema != from_schema || step.to_schema > target {
        return Err(ObserverError::State {
            path: root.join(".ai/cockpit.toml"),
            message: "migration step is not an adjacent reviewed edge".into(),
        });
    }
    let preserved_before = preserved_evidence_digest(&root)?;
    let migration_id = format!(
        "schema-{}-to-{}-{}",
        step.from_schema,
        step.to_schema,
        now().replace([':', '.'], "-")
    );
    profile.repository_schema_version = step.to_schema;
    manifest.repository_schema_version = step.to_schema;
    let ai = root.join(".ai");
    let config_text = render_repository_config(
        &ai.join("cockpit.toml"),
        &RepositoryConfig {
            repository_schema_version: step.to_schema,
            ..config
        },
    )?;
    let project_value = serde_json::to_value(&profile).map_err(|error| ObserverError::State {
        path: ai.join("project.json"),
        message: error.to_string(),
    })?;
    let manifest_value = serde_json::to_value(&manifest).map_err(|error| ObserverError::State {
        path: ai.join("agent-interface.json"),
        message: error.to_string(),
    })?;
    atomic_write(&ai.join("cockpit.toml"), config_text.as_bytes())?;
    atomic_json(&ai.join("project.json"), &project_value)?;
    atomic_json(&ai.join("agent-interface.json"), &manifest_value)?;
    let mut after = config_text.into_bytes();
    after.push(0);
    after.extend_from_slice(&serde_json::to_vec_pretty(&project_value).map_err(|error| {
        ObserverError::State {
            path: ai.join("project.json"),
            message: error.to_string(),
        }
    })?);
    after.push(0);
    after.extend_from_slice(
        &serde_json::to_vec_pretty(&manifest_value).map_err(|error| ObserverError::State {
            path: ai.join("agent-interface.json"),
            message: error.to_string(),
        })?,
    );
    let preserved_after = preserved_evidence_digest(&root)?;
    if preserved_before != preserved_after {
        return Err(ObserverError::State {
            path: root.join(".ai"),
            message: "historical evidence changed while applying migration".into(),
        });
    }
    let receipt = MigrationReceipt {
        schema_version: 1,
        migration_id: migration_id.clone(),
        from_schema,
        to_schema: step.to_schema,
        runtime_version: runtime.runtime_version.clone(),
        runtime_digest: runtime.runtime_digest.clone(),
        before_digest: Digest::sha256_bytes(&before),
        after_digest: Digest::sha256_bytes(&after),
        changes: vec![
            ".ai/cockpit.toml".into(),
            ".ai/project.json".into(),
            ".ai/agent-interface.json".into(),
        ],
        result: "completed".into(),
        created_at: now(),
        step,
        chain_length: chain.len(),
        preserved_evidence_digest: preserved_after,
        preserved_paths: MIGRATION_PRESERVED_PATHS
            .iter()
            .map(|path| (*path).into())
            .collect(),
    };
    let migrations = ai.join("migrations");
    fs::create_dir_all(&migrations).map_err(|source| ObserverError::Read {
        path: migrations.clone(),
        source,
    })?;
    let receipt_value = serde_json::to_value(&receipt).map_err(|error| ObserverError::State {
        path: migrations.clone(),
        message: error.to_string(),
    })?;
    atomic_json(
        &migrations.join(format!("{migration_id}.json")),
        &receipt_value,
    )?;
    Ok(receipt)
}
