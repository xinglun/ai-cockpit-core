use super::*;

#[path = "repository_attachment/hosted_attachment_rule.rs"]
mod hosted_attachment_rule;
use hosted_attachment_rule::hosted_attachment_matches;

#[path = "repository_attachment/project_rule_template.rs"]
mod project_rule_template;
pub use project_rule_template::provide_initial_project_rule_template;

#[path = "repository_attachment/repeat_attachment_rule.rs"]
mod repeat_attachment_rule;
use repeat_attachment_rule::primary_attachment_config_requires_publication;

pub fn attach(root: &Path) -> Result<AttachedProfile, ObserverError> {
    attach_with_initial_development_base(root, None)
}

pub fn attachment_requires_base_choice(root: &Path) -> Result<bool, ObserverError> {
    let git = cockpit_git::GitRepository::discover(root).map_err(|error| ObserverError::State {
        path: root.into(),
        message: error.to_string(),
    })?;
    let topology = git.topology().map_err(|error| ObserverError::State {
        path: root.into(),
        message: error.to_string(),
    })?;
    if topology.kind == cockpit_git::GitTopologyKind::LinkedWorktree {
        return Ok(false);
    }
    Ok(tracked_development_base::read_project_config(&topology.repository_root)?.is_none())
}

pub(crate) fn linked_attachment_error(
    root: &Path,
    detail: impl std::fmt::Display,
) -> ObserverError {
    ObserverError::State {
        path: root.into(),
        message: detail.to_string(),
    }
}

pub(crate) const ATTACHMENT_ARTIFACTS: [&str; 3] =
    ["cockpit.toml", "project.json", "agent-interface.json"];

pub(crate) fn read_attachment_artifact(
    directory: &Dir,
    display: &Path,
    name: &str,
) -> Result<Option<Vec<u8>>, ObserverError> {
    let path = display.join(name);
    match directory.symlink_metadata(name) {
        Ok(meta) if meta.file_type().is_file() => read_cap_file_nofollow_bounded(
            directory,
            name,
            &path,
            MAX_VERIFICATION_IDENTITY_FILE_BYTES,
        )
        .map(Some),
        Ok(_) => Err(linked_attachment_error(
            &path,
            "attachment artifact must be a regular file",
        )),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(source) => Err(ObserverError::Read { path, source }),
    }
}

pub(crate) struct LinkedAttachmentDirectory {
    pub(crate) pinned: legacy_closeout_source::PinnedRoot,
    pub(crate) root: PathBuf,
}

impl LinkedAttachmentDirectory {
    pub(crate) fn open(root: &Path) -> Result<Self, ObserverError> {
        let pinned = legacy_closeout_source::PinnedRoot::open(root)?;
        Ok(Self {
            pinned,
            root: root.into(),
        })
    }

    pub(crate) fn ai(&self) -> Result<Option<Dir>, ObserverError> {
        let parent = self.pinned.directory()?;
        let path = self.root.join(".ai");
        match parent.symlink_metadata(".ai") {
            Ok(meta) if meta.file_type().is_dir() => {
                open_cap_directory_nofollow_strict(&parent, ".ai", &path).map(Some)
            }
            Ok(_) => Err(linked_attachment_error(
                &path,
                ".ai must be a regular directory. Keep the existing entry unchanged; for a linked checkout, use a fresh linked worktree.",
            )),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(source) => Err(ObserverError::Read { path, source }),
        }
    }

    pub(crate) fn binding(
        &self,
        permit_unpublished: bool,
    ) -> Result<Option<(RepositoryConfig, AttachedProfile)>, ObserverError> {
        let Some(ai) = self.ai()? else {
            return Ok(None);
        };
        let path = self.root.join(".ai");
        let read = |name| read_attachment_artifact(&ai, &path, name);
        let [config_name, profile_name, interface_name] = ATTACHMENT_ARTIFACTS;
        let (config, profile, interface) = match (
            read(config_name)?,
            read(profile_name)?,
            read(interface_name)?,
        ) {
            (None, None, None) => return Ok(None),
            (None, _, _) if permit_unpublished => return Ok(None),
            (Some(config), Some(profile), Some(interface)) => (config, profile, interface),
            _ => {
                return Err(linked_attachment_error(
                    &path,
                    "attachment artifacts are partial",
                ));
            }
        };
        let config = std::str::from_utf8(&config)
            .map_err(|error| linked_attachment_error(&path.join(config_name), error))?;
        let config = current_repository_config(&path.join(config_name), config)?;
        let profile: AttachedProfile = serde_json::from_slice(&profile)
            .map_err(|error| linked_attachment_error(&path.join(profile_name), error))?;
        let interface: AgentInterfaceManifest = serde_json::from_slice(&interface)
            .map_err(|error| linked_attachment_error(&path.join(interface_name), error))?;
        if config.repository_id.parse::<Digest>().is_err()
            || config.repository_id == path_derived_repository_id(&self.root).to_string()
            || config.repository_id != profile.repository_id
            || config.repository_id != interface.repository_id
            || config.repository_schema_version != profile.repository_schema_version
            || config.repository_schema_version != interface.repository_schema_version
            || config.protocol_version != interface.protocol_version
        {
            return Err(linked_attachment_error(
                &path,
                "attachment identity or schema conflicts",
            ));
        }
        attached_profile_digest(&profile, &path.join(profile_name))?;
        self.pinned.require_current()?;
        Ok(Some((config, profile)))
    }

    pub(crate) fn require_replayable_prefix(
        &self,
        draft: &AttachmentDraft,
    ) -> Result<(), ObserverError> {
        let Some(ai) = self.ai()? else {
            return Ok(());
        };
        let path = self.root.join(".ai");
        let [config, profile, interface] = ATTACHMENT_ARTIFACTS;
        let read = |name| read_attachment_artifact(&ai, &path, name);
        let committed = read(config)?;
        let proposals = path.join("decisions");
        let proposal = match ai.symlink_metadata("decisions") {
            Ok(metadata) if metadata.file_type().is_dir() => {
                let directory = open_cap_directory_nofollow_strict(&ai, "decisions", &proposals)?;
                read_attachment_artifact(&directory, &proposals, "profile-v1.json")?
            }
            Ok(_) => {
                return Err(linked_attachment_error(
                    &proposals,
                    "decisions must be a regular directory",
                ));
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(source) => {
                return Err(ObserverError::Read {
                    path: proposals,
                    source,
                });
            }
        };
        let manifest = read(interface)?;
        let project = read(profile)?;
        let mut gap = false;
        for (relative, observed, expected) in [
            (profile, project, draft.profile.as_slice()),
            (interface, manifest, draft.interface.as_slice()),
            (
                "decisions/profile-v1.json",
                proposal,
                draft.proposal.as_slice(),
            ),
            (config, committed, draft.config.as_bytes()),
        ] {
            if let Some(observed) = observed {
                if observed.as_slice() != expected {
                    return Err(linked_attachment_error(
                        &path.join(relative),
                        "attachment artifact conflicts with the verified local plan",
                    ));
                }
                if gap {
                    return Err(linked_attachment_error(
                        &path.join(relative),
                        "attachment artifacts are partial but do not match the safe publication order",
                    ));
                }
            } else {
                gap = true;
            }
        }
        self.pinned.require_current()
    }

    pub(crate) fn prepare_storage(&self) -> Result<LinkedAttachmentStorage, ObserverError> {
        self.pinned.require_current()?;
        let parent = self.pinned.directory()?;
        let create = |parent: &Dir, name: &str, display: &Path| {
            match parent.create_dir(name) {
                Ok(()) => (),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => (),
                Err(source) => {
                    return Err(ObserverError::Read {
                        path: display.into(),
                        source,
                    });
                }
            }
            open_cap_directory_nofollow_strict(parent, name, display)
        };
        let path = self.root.join(".ai");
        let ai = create(&parent, ".ai", &path)?;
        let items = create(&ai, "work-items", &path.join("work-items"))?;
        create(&items, "active", &path.join("work-items/active"))?;
        create(&items, "archive", &path.join("work-items/archive"))?;
        let decisions = create(&ai, "decisions", &path.join("decisions"))?;
        create(&ai, "evidence", &path.join("evidence"))?;
        create(&ai, "knowledge", &path.join("knowledge"))?;
        Ok(LinkedAttachmentStorage {
            parent,
            ai,
            decisions,
        })
    }
}

pub(crate) struct LinkedAttachmentStorage {
    pub(crate) parent: Dir,
    pub(crate) ai: Dir,
    pub(crate) decisions: Dir,
}

impl LinkedAttachmentStorage {
    pub(crate) fn write(&self, path: &Path, bytes: &[u8]) -> Result<(), ObserverError> {
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| {
                linked_attachment_error(path, "invalid local attachment artifact name")
            })?;
        let directory = if name == "profile-v1.json" {
            &self.decisions
        } else {
            &self.ai
        };
        evidence_store::write_cap_immutable(directory, name, path, bytes).map(|_| ())
    }

    pub(crate) fn require_current(&self, root: &Path) -> Result<(), ObserverError> {
        let path = root.join(".ai");
        let current_root = legacy_closeout_source::PinnedRoot::open(root)?.directory()?;
        let current_ai = open_cap_directory_nofollow_strict(&current_root, ".ai", &path)?;
        if legacy_closeout_source::directory_identity(root, &self.parent)?
            != legacy_closeout_source::directory_identity(root, &current_root)?
            || legacy_closeout_source::directory_identity(&path, &self.ai)?
                != legacy_closeout_source::directory_identity(&path, &current_ai)?
        {
            return Err(linked_attachment_error(
                &path,
                "attachment destination changed",
            ));
        }
        Ok(())
    }
}

pub(crate) fn linked_primary_config(
    root: &Path,
    topology: &cockpit_git::GitTopology,
) -> Result<RepositoryConfig, ObserverError> {
    let primary = tracked_development_base::project_checkout(root)?;
    let primary_git = cockpit_git::GitRepository::discover(&primary)
        .and_then(|git| git.topology())
        .map_err(|error| linked_attachment_error(root, error))?;
    if primary == root
        || primary_git.repository_root != primary
        || primary_git.kind != cockpit_git::GitTopologyKind::PrimaryWorktree
        || topology.common_dir != primary_git.common_dir
        || !git_worktree_records(&primary)?.into_iter().any(|entry| {
            entry
                .path
                .and_then(|path| fs::canonicalize(path).ok())
                .as_deref()
                == Some(root)
        })
    {
        return Err(linked_attachment_error(
            root,
            "Git did not confirm the same registered worktree project",
        ));
    }
    let (config, _) = LinkedAttachmentDirectory::open(&primary)?
        .binding(false)?
        .ok_or_else(|| linked_attachment_error(root, "the primary Git checkout is not attached"))?;
    if let Some(base) = config.development_base.as_ref() {
        tracked_development_base::resolve_tracked_development_base(&primary, base)?;
    }
    Ok(config)
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AttachedCheckoutIdentity {
    checkout: PathBuf,
    git_directory: PathBuf,
    common_directory: PathBuf,
    repository: Digest,
}

impl AttachedCheckoutIdentity {
    pub fn checkout(&self) -> &Path {
        &self.checkout
    }

    pub(crate) fn same_registered_project(&self, other: &Self) -> bool {
        self.repository == other.repository && self.common_directory == other.common_directory
    }

    pub fn repository(&self) -> &Digest {
        &self.repository
    }
}

pub fn observe_attached_checkout_identity(
    checkout: &Path,
    expected_repository: &Digest,
) -> Result<AttachedCheckoutIdentity, ObserverError> {
    cockpit_git::with_read_only_observation(|| {
        let root = fs::canonicalize(checkout)
            .map_err(|source| linked_attachment_error(checkout, source))?;
        let git = cockpit_git::GitRepository::discover(&root)
            .map_err(|error| linked_attachment_error(&root, error))?;
        let topology = git
            .topology()
            .map_err(|error| linked_attachment_error(&root, error))?;
        if topology.repository_root != root {
            return Err(linked_attachment_error(
                &root,
                "expected the exact attached checkout root",
            ));
        }
        let (config, _) = LinkedAttachmentDirectory::open(&root)?
            .binding(false)?
            .ok_or_else(|| linked_attachment_error(&root, "complete attachment is required"))?;
        if topology.kind == cockpit_git::GitTopologyKind::LinkedWorktree
            && linked_primary_config(&root, &topology)? != config
        {
            return Err(linked_attachment_error(
                &root,
                "linked attachment differs from its registered primary",
            ));
        }
        let repository = hosted_attachment_matches!(
            config.repository_id.parse::<Digest>().ok(),
            expected_repository
        )
        .ok_or_else(|| {
            linked_attachment_error(&root, "attachment differs from the bound repository")
        })?;
        Ok(AttachedCheckoutIdentity {
            checkout: root,
            git_directory: topology.git_dir,
            common_directory: topology.common_dir,
            repository,
        })
    })
}

pub fn attach_with_development_base(
    root: &Path,
    selection: &cockpit_protocol::DevelopmentBaseSelection,
) -> Result<AttachedProfile, ObserverError> {
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    if tracked_development_base::project_checkout(&root)? != root {
        return Err(ObserverError::State {
            path: root,
            message: "change the project development base from its primary Git checkout".into(),
        });
    }
    tracked_development_base::resolve_tracked_development_base(&root, selection)?;
    let config_path = root.join(".ai/cockpit.toml");
    let Some(existing) = tracked_development_base::read_project_config(&root)? else {
        return attach_with_initial_development_base(&root, Some(selection.clone()));
    };
    let mut config = current_repository_config(&config_path, &existing)?;
    let profile_path = root.join(".ai/project.json");
    let profile: AttachedProfile = read_json(&profile_path).and_then(|value| {
        serde_json::from_value(value).map_err(|error| ObserverError::State {
            path: profile_path.clone(),
            message: error.to_string(),
        })
    })?;
    if config.repository_id != profile.repository_id
        || config.repository_schema_version != profile.repository_schema_version
        || config.repository_id.parse::<Digest>().is_err()
    {
        return Err(ObserverError::State {
            path: profile_path,
            message: "the attached profile does not match the repository identity and schema"
                .into(),
        });
    }
    if config.development_base.as_ref() != Some(selection) {
        require_no_active_work_items_in_project_checkout(&root)?;
        config.development_base = Some(selection.clone());
        write_repository_config(&config_path, &config)?;
    }
    Ok(profile)
}

pub(crate) fn require_no_active_work_items_in_project_checkout(
    root: &Path,
) -> Result<(), ObserverError> {
    let active = root.join(".ai/work-items/active");
    let entries = match fs::read_dir(&active) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(source) => {
            return Err(ObserverError::Read {
                path: active,
                source,
            });
        }
    };
    for entry in entries {
        let entry = entry.map_err(|source| ObserverError::Read {
            path: active.clone(),
            source,
        })?;
        if entry
            .file_name()
            .to_string_lossy()
            .ends_with(".contract.json")
        {
            return Err(ObserverError::State {
                path: entry.path(),
                message: "finish active Work Items in the primary checkout before changing the project development base".into(),
            });
        }
    }
    Ok(())
}

pub(crate) fn current_repository_config(
    path: &Path,
    stored: &str,
) -> Result<RepositoryConfig, ObserverError> {
    let config: RepositoryConfig =
        toml::from_str(stored).map_err(|error| ObserverError::State {
            path: path.into(),
            message: error.to_string(),
        })?;
    validate_protocol_version(config.protocol_version).map_err(|error| ObserverError::State {
        path: path.into(),
        message: error.to_string(),
    })?;
    if config.repository_schema_version != cockpit_protocol::REPOSITORY_SCHEMA_VERSION {
        return Err(ObserverError::State {
            path: path.into(),
            message: format!(
                "repository schema {} requires explicit migration to {}",
                config.repository_schema_version,
                cockpit_protocol::REPOSITORY_SCHEMA_VERSION
            ),
        });
    }
    Ok(config)
}

pub(crate) fn render_repository_config(
    path: &Path,
    config: &RepositoryConfig,
) -> Result<String, ObserverError> {
    toml::to_string(config).map_err(|error| ObserverError::State {
        path: path.into(),
        message: error.to_string(),
    })
}

pub(crate) fn write_repository_config(
    path: &Path,
    config: &RepositoryConfig,
) -> Result<(), ObserverError> {
    atomic_write(path, render_repository_config(path, config)?.as_bytes())
}

pub(crate) fn attach_with_initial_development_base(
    root: &Path,
    initial_development_base: Option<cockpit_protocol::DevelopmentBaseSelection>,
) -> Result<AttachedProfile, ObserverError> {
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let git =
        cockpit_git::GitRepository::discover(&root).map_err(|error| ObserverError::State {
            path: root.clone(),
            message: error.to_string(),
        })?;
    let topology = git.topology().map_err(|error| ObserverError::State {
        path: root.clone(),
        message: error.to_string(),
    })?;
    if topology.kind == cockpit_git::GitTopologyKind::LinkedWorktree {
        let linked = || {
            if topology.repository_root != root {
                return Err(linked_attachment_error(
                    &root,
                    "attach must address the linked worktree root",
                ));
            }
            let config = linked_primary_config(&root, &topology)?;
            let directory = LinkedAttachmentDirectory::open(&root)?;
            if let Some((existing, profile)) = directory.binding(true)? {
                if existing != config {
                    return Err(linked_attachment_error(
                        &root,
                        "local attachment conflicts with the primary identity or development base",
                    ));
                }
                return Ok(profile);
            }
            let observation = super::repository_profile::observe_initial_profile(&git, &root)?;
            let require_current = || {
                let current = git
                    .topology()
                    .map_err(|error| linked_attachment_error(&root, error))?;
                if current.kind != topology.kind
                    || current.worktree_path != topology.worktree_path
                    || current.git_dir != topology.git_dir
                    || current.common_dir != topology.common_dir
                {
                    return Err(linked_attachment_error(
                        &root,
                        "the Git registration changed during attachment",
                    ));
                }
                if linked_primary_config(&root, &current)? != config {
                    return Err(linked_attachment_error(
                        &root,
                        "the primary identity or development base changed during attachment",
                    ));
                }
                Ok(())
            };
            initialize_attachment(
                &root,
                observation,
                &config,
                Some((&directory, &require_current)),
                None,
            )
        };
        return linked().map_err(|error| {
            linked_attachment_error(&root, format!(
                "linked_attachment_held: {error}; keep existing artifacts unchanged. Retry after an in-progress attachment completes, inspect the primary checkout attachment, or use a fresh linked worktree if local artifacts conflict."
            ))
        });
    }
    let ai = root.join(".ai");
    let config_path = ai.join("cockpit.toml");
    let legacy_id = path_derived_repository_id(&root).to_string();
    let mut id = new_repository_id().to_string();
    let default_attachment = initial_development_base.is_none();
    let mut development_base = initial_development_base;
    let mut preserved_primary_config = None;
    let directory = LinkedAttachmentDirectory::open(&root)?;
    if let Some(storage) = directory.ai()?
        && let Some(existing) = read_attachment_artifact(&storage, &ai, "cockpit.toml")?
    {
        let stored = std::str::from_utf8(&existing)
            .map_err(|error| linked_attachment_error(&config_path, error))?;
        let config = current_repository_config(&config_path, stored)?;
        if let Some(profile) = read_attachment_artifact(&storage, &ai, "project.json")?
            && serde_json::from_slice::<AttachedProfile>(&profile)
                .is_ok_and(|profile| profile.state == "calibrated")
        {
            let (_, current) = directory.binding(false)?.ok_or_else(|| {
                linked_attachment_error(&root, "calibrated attachment is unavailable")
            })?;
            return Ok(current);
        }
        development_base = config.development_base.clone();
        if config.repository_id == legacy_id {
        } else if config.repository_id.parse::<Digest>().is_ok() {
            id = config.repository_id.clone();
            if default_attachment {
                preserved_primary_config = Some((existing, config));
            }
        } else {
            return Err(ObserverError::State {
                path: config_path.clone(),
                message: "repository identity is not a valid stable digest".into(),
            });
        }
    }
    let observation = super::repository_profile::observe_initial_profile(&git, &root)?;
    for directory in [
        ai.join("work-items/active"),
        ai.join("work-items/archive"),
        ai.join("decisions"),
        ai.join("evidence"),
        ai.join("knowledge"),
    ] {
        fs::create_dir_all(&directory).map_err(|source| ObserverError::Read {
            path: directory,
            source,
        })?;
    }
    let initial_config = RepositoryConfig {
        file_size: None,
        protocol_version: 1,
        repository_schema_version: cockpit_protocol::REPOSITORY_SCHEMA_VERSION,
        repository_id: id,
        development_base,
    };
    initialize_attachment(
        &root,
        observation,
        preserved_primary_config
            .as_ref()
            .map_or(&initial_config, |(_, config)| config),
        None,
        preserved_primary_config
            .as_ref()
            .map(|(existing, _)| existing.as_slice()),
    )
}

pub(crate) struct AttachmentDraft {
    pub(crate) config: String,
    pub(crate) profile: Vec<u8>,
    pub(crate) interface: Vec<u8>,
    pub(crate) proposal: Vec<u8>,
}

pub(crate) type LinkedAttachmentPublication<'a> = (
    &'a LinkedAttachmentDirectory,
    &'a dyn Fn() -> Result<(), ObserverError>,
);

pub(crate) fn initialize_attachment(
    root: &Path,
    observation: RepositoryObservation,
    config: &RepositoryConfig,
    linked: Option<LinkedAttachmentPublication<'_>>,
    preserved_primary_config: Option<&[u8]>,
) -> Result<AttachedProfile, ObserverError> {
    let ai = root.join(".ai");
    let config_path = ai.join("cockpit.toml");
    let id = config.repository_id.clone();
    let profile_digest = cockpit_protocol::digest_json(&cockpit_protocol::ProjectProfile {
        profile_version: 1,
        repository_id: id.clone(),
        tests: observation.quality_commands.clone(),
        build_systems: observation
            .build_systems
            .iter()
            .map(|value| format!("{value:?}"))
            .collect(),
    })
    .map_err(|error| ObserverError::State {
        path: ai.join("project.json"),
        message: error.to_string(),
    })?;
    let profile = AttachedProfile {
        profile_version: 1,
        repository_id: id,
        repository_schema_version: cockpit_protocol::REPOSITORY_SCHEMA_VERSION,
        state: "calibration_required".into(),
        profile_digest: Some(profile_digest.clone()),
        tests: observation.quality_commands,
        build_systems: observation
            .build_systems
            .iter()
            .map(|value| format!("{value:?}"))
            .collect(),
    };
    let encoded = serde_json::to_vec_pretty(&profile).map_err(|error| ObserverError::State {
        path: ai.join("project.json"),
        message: error.to_string(),
    })?;
    let manifest = AgentInterfaceManifest {
        schema_version: 1,
        protocol_version: 1,
        repository_schema_version: cockpit_protocol::REPOSITORY_SCHEMA_VERSION,
        interface_version: 1,
        repository_id: profile.repository_id.clone(),
        root_binding: AgentRootBinding {
            binding_type: "manifest-parent".into(),
        },
        capabilities: cockpit_protocol::AGENT_INTERFACE_CAPABILITIES
            .iter()
            .map(|capability| (*capability).into())
            .collect(),
        interfaces: AgentInterfaces {
            cli: AgentInterfaceAvailability {
                available: true,
                transport: None,
            },
            mcp: AgentInterfaceAvailability {
                available: true,
                transport: Some("stdio".into()),
            },
        },
        adapter: AgentAdapterCompatibility { required: false },
        adapter_state: "unconfigured".into(),
    };
    let manifest = serde_json::to_vec_pretty(&manifest).map_err(|error| ObserverError::State {
        path: ai.join("agent-interface.json"),
        message: error.to_string(),
    })?;
    let proposal = serde_json::json!({
        "kind": "project_profile_initialization",
        "profileVersion": 1,
        "profileDigest": profile_digest,
        "state": "calibration_required",
    });
    let draft = AttachmentDraft {
        config: render_repository_config(&config_path, config)?,
        profile: encoded,
        interface: manifest,
        proposal: serde_json::to_vec_pretty(&proposal).map_err(|error| ObserverError::State {
            path: ai.join("decisions/profile-v1.json"),
            message: error.to_string(),
        })?,
    };
    let artifacts = [
        (ai.join("project.json"), draft.profile.as_slice()),
        (ai.join("agent-interface.json"), draft.interface.as_slice()),
        (
            ai.join("decisions/profile-v1.json"),
            draft.proposal.as_slice(),
        ),
    ];
    if let Some((directory, require_current)) = linked {
        directory.require_replayable_prefix(&draft)?;
        require_current()?;
        let storage = directory.prepare_storage()?;
        initialize_repository_guide_anchored(root, &storage.parent, &storage.ai)?;
        for (path, bytes) in artifacts {
            storage.write(&path, bytes)?;
        }
        storage.require_current(root)?;
        require_current()?;
        storage.write(&config_path, draft.config.as_bytes())?;
        storage.require_current(root)?;
    } else {
        if primary_attachment_config_requires_publication!(preserved_primary_config.is_some()) {
            atomic_write(&config_path, draft.config.as_bytes())?;
        } else {
            let directory = LinkedAttachmentDirectory::open(root)?;
            let storage = directory.ai()?.ok_or_else(|| {
                linked_attachment_error(root, "attachment configuration disappeared; retry attach")
            })?;
            let current = read_attachment_artifact(&storage, &ai, "cockpit.toml")?;
            if current.as_deref() != preserved_primary_config {
                return Err(linked_attachment_error(
                    &config_path,
                    "attachment configuration changed; preserve it and retry attach",
                ));
            }
            directory.pinned.require_current()?;
        }
        for (path, bytes) in artifacts {
            atomic_write(&path, bytes)?;
        }
        initialize_repository_guide(root)?;
    }
    Ok(profile)
}

pub(crate) fn initialize_repository_guide(root: &Path) -> Result<(), ObserverError> {
    let root_dir = legacy_closeout_source::PinnedRoot::open(root)?.directory()?;
    let ai_path = root.join(".ai");
    let ai = open_cap_directory_nofollow_strict(&root_dir, ".ai", &ai_path)?;
    initialize_repository_guide_anchored(root, &root_dir, &ai)
}

pub(crate) fn initialize_repository_guide_anchored(
    root: &Path,
    root_dir: &Dir,
    ai: &Dir,
) -> Result<(), ObserverError> {
    let template_name = "repository-readme.template.md";
    let agents_path = root.join("agents");
    let template_path = agents_path.join(template_name);
    let has_template = match root_dir.symlink_metadata(Path::new("agents").join(template_name)) {
        Ok(_) => true,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
        Err(source) => {
            return Err(ObserverError::Read {
                path: template_path,
                source,
            });
        }
    };

    let ai_path = root.join(".ai");
    let guide_path = ai_path.join("README.md");
    match ai.symlink_metadata("README.md") {
        Ok(metadata) if metadata.file_type().is_file() => return Ok(()),
        Ok(_) => {
            return Err(ObserverError::State {
                path: guide_path,
                message: "repository guide must be a regular file".into(),
            });
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(source) => {
            return Err(ObserverError::Read {
                path: guide_path,
                source,
            });
        }
    }

    let guide = if has_template {
        let agents = open_cap_directory_nofollow_strict(root_dir, "agents", &agents_path)?;
        let template =
            read_cap_file_nofollow_bounded(&agents, template_name, &template_path, 16 * 1024)?;
        repository_guide_bytes(&template).to_vec()
    } else {
        b"# AI Cockpit\n\nDiscover the public CLI with `ai-cockpit help --format json`.\n".to_vec()
    };
    evidence_store::write_cap_immutable(ai, "README.md", &guide_path, &guide)?;
    Ok(())
}

fn repository_guide_bytes(template: &[u8]) -> &[u8] {
    let Some(start) = template
        .strip_prefix(b"---\n")
        .or_else(|| template.strip_prefix(b"---\r\n"))
    else {
        return template;
    };
    let mut consumed = 0;
    let mut source_metadata = false;
    for line in start.split_inclusive(|byte| *byte == b'\n') {
        consumed += line.len();
        match line {
            b"guideTemplate: source-without-metadata\n"
            | b"guideTemplate: source-without-metadata\r\n" => source_metadata = true,
            b"---\n" | b"---\r\n" => {
                return if source_metadata {
                    let body = &start[consumed..];
                    body.strip_prefix(b"\r\n")
                        .or_else(|| body.strip_prefix(b"\n"))
                        .unwrap_or(body)
                } else {
                    template
                };
            }
            _ => {}
        }
    }
    template
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repository_guide_checks_optional_template_from_held_root() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().canonicalize().unwrap();
        let ai_path = root.join(".ai");
        fs::create_dir(&ai_path).unwrap();
        let root_dir = legacy_closeout_source::PinnedRoot::open(&root)
            .unwrap()
            .directory()
            .unwrap();
        let ai = open_cap_directory_nofollow_strict(&root_dir, ".ai", &ai_path).unwrap();

        initialize_repository_guide_anchored(&root, &root_dir, &ai).unwrap();
        let guide = ai_path.join("README.md");
        assert_eq!(
            fs::read(&guide).unwrap(),
            b"# AI Cockpit\n\nDiscover the public CLI with `ai-cockpit help --format json`.\n"
        );
        fs::remove_file(&guide).unwrap();

        let agents = root.join("agents");
        fs::create_dir(&agents).unwrap();
        let template = agents.join("repository-readme.template.md");
        let source =
            b"---\r\nguideTemplate: source-without-metadata\r\n---\r\n\r\n# Fixture guide\r\n";
        fs::write(&template, source).unwrap();
        initialize_repository_guide_anchored(&root, &root_dir, &ai).unwrap();
        assert_eq!(fs::read(&guide).unwrap(), b"# Fixture guide\r\n");
        assert_eq!(fs::read(template).unwrap(), source);
    }
}
