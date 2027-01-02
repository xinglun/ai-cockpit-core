use super::*;

const PROFILE_CONFIGURATION: &[&str] = &[
    "Cargo.toml",
    "Cargo.lock",
    "package.json",
    "package-lock.json",
    "pnpm-lock.yaml",
    "yarn.lock",
    "pyproject.toml",
    "poetry.lock",
    "go.mod",
    "go.sum",
    "Makefile",
    "playwright.config.ts",
    "playwright.config.js",
];

const PROFILE_CONFIGURATION_LIMIT: u64 = 1024 * 1024;
const PROFILE_METADATA_BUDGET: std::time::Duration = std::time::Duration::from_secs(10);
const PROFILE_DIRECTORY_DEPTH_LIMIT: usize = 64;

struct ProfileInputs {
    pinned: legacy_closeout_source::PinnedRoot,
    paths: BTreeSet<String>,
    changed_paths: BTreeSet<String>,
    cache_key: Digest,
    configuration_digest: Digest,
    configuration_reads: usize,
    skipped_configuration: Vec<String>,
    working_changes: bool,
}

impl ProfileInputs {
    fn read(git: &cockpit_git::GitRepository, root: &Path) -> Result<Self, ObserverError> {
        if fs::canonicalize(git.root()).ok().as_deref() != Some(root) {
            return Err(ObserverError::SnapshotRootMismatch);
        }
        let mut inventory = git
            .profile_inventory()
            .map_err(|error| profile_inventory_error(root, error))?;
        let pinned = legacy_closeout_source::PinnedRoot::open(root)?;
        let directory = pinned.directory()?;
        let (mut paths, working_changed) =
            observe_tracked_paths(root, &directory, &inventory.tracked_paths)?;
        let working_changes = !working_changed.is_empty();
        inventory.changed_paths.extend(working_changed);
        let mut configuration = Sha256::new();
        let mut configuration_reads = 0;
        let mut skipped_configuration = Vec::new();
        for &name in PROFILE_CONFIGURATION {
            let path = root.join(name);
            let readable = match directory.symlink_metadata(name) {
                Ok(metadata) => {
                    regular_profile_file(&metadata) && metadata.len() <= PROFILE_CONFIGURATION_LIMIT
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(_) => false,
            };
            let bytes = readable
                .then(|| {
                    legacy_closeout_source::read_regular_cap_bounded(
                        &directory,
                        name,
                        &path,
                        PROFILE_CONFIGURATION_LIMIT,
                    )
                    .ok()
                })
                .flatten();
            let Some(bytes) = bytes else {
                paths.remove(name);
                inventory.changed_paths.remove(name);
                skipped_configuration.push(name.to_owned());
                continue;
            };
            configuration.update(name.as_bytes());
            configuration.update([0]);
            configuration.update(Sha256::digest(&bytes));
            configuration_reads += 1;
            if paths.insert(name.to_owned()) {
                inventory.changed_paths.insert(name.to_owned());
            }
        }
        pinned.require_current()?;
        let configuration_digest = Digest::sha256_bytes(&configuration.finalize());
        let cache_key = cockpit_protocol::digest_json(&(
            "repository-profile-inventory-v2",
            &inventory.index_digest,
            &configuration_digest,
            &inventory.changed_paths,
            &skipped_configuration,
        ))
        .map_err(|error| profile_inventory_error(root, error))?;
        Ok(Self {
            pinned,
            paths,
            changed_paths: inventory.changed_paths,
            cache_key,
            configuration_digest,
            configuration_reads,
            skipped_configuration,
            working_changes,
        })
    }
}

fn observe_tracked_paths(
    root: &Path,
    directory: &Dir,
    tracked: &BTreeMap<String, cockpit_git::TrackedProfileEntry>,
) -> Result<(BTreeSet<String>, BTreeSet<String>), ObserverError> {
    let start = Instant::now();
    let mut last_parent = None;
    let mut opened_parent = None;
    let mut present = BTreeSet::new();
    let mut changed = BTreeSet::new();
    for (path, entry) in tracked {
        if start.elapsed() >= PROFILE_METADATA_BUDGET {
            return Err(profile_inventory_error(
                root,
                "tracked path metadata budget exceeded",
            ));
        }
        let (parent, name) = path.rsplit_once('/').unwrap_or(("", path));
        if last_parent != Some(parent) {
            opened_parent = open_tracked_parent(root, directory, parent)?;
            last_parent = Some(parent);
        }
        if !safe_profile_component(name) {
            return Err(profile_inventory_error(
                root,
                "unsafe tracked path component",
            ));
        }
        let metadata = opened_parent
            .as_ref()
            .and_then(|directory| directory.symlink_metadata(name).ok());
        match metadata {
            Some(metadata) if regular_profile_file(&metadata) => {
                present.insert(path.clone());
                if !matches_index_metadata(&metadata, entry) {
                    changed.insert(path.clone());
                }
            }
            None if entry.skip_worktree => {
                present.insert(path.clone());
            }
            _ => {
                changed.insert(path.clone());
            }
        }
    }
    Ok((present, changed))
}

fn open_tracked_parent(
    root: &Path,
    directory: &Dir,
    parent: &str,
) -> Result<Option<Dir>, ObserverError> {
    let mut current = directory
        .try_clone()
        .map_err(|error| profile_inventory_error(root, error))?;
    let mut display = root.to_path_buf();
    for (depth, component) in parent
        .split('/')
        .filter(|part| !part.is_empty())
        .enumerate()
    {
        if depth >= PROFILE_DIRECTORY_DEPTH_LIMIT || !safe_profile_component(component) {
            return Err(profile_inventory_error(
                root,
                "unsafe or over-depth tracked path",
            ));
        }
        display.push(component);
        if !current
            .symlink_metadata(component)
            .is_ok_and(|meta| meta.file_type().is_dir() && !profile_reparse_point(&meta))
        {
            return Ok(None);
        }
        let Ok(next) = open_cap_directory_nofollow_strict(&current, component, &display) else {
            return Ok(None);
        };
        if !next
            .dir_metadata()
            .is_ok_and(|meta| !profile_reparse_point(&meta))
        {
            return Ok(None);
        }
        current = next;
    }
    Ok(Some(current))
}

fn safe_profile_component(component: &str) -> bool {
    let mut components = Path::new(component).components();
    matches!(components.next(), Some(std::path::Component::Normal(name)) if name == component)
        && components.next().is_none()
}

fn regular_profile_file(metadata: &cap_std::fs::Metadata) -> bool {
    metadata.file_type().is_file() && !profile_reparse_point(metadata)
}

#[cfg(windows)]
fn profile_reparse_point(metadata: &cap_std::fs::Metadata) -> bool {
    use cap_std::fs::MetadataExt;
    const REPARSE_POINT: u32 = 0x400;
    metadata.file_attributes() & REPARSE_POINT != 0
}

#[cfg(not(windows))]
fn profile_reparse_point(_metadata: &cap_std::fs::Metadata) -> bool {
    false
}

fn matches_index_metadata(
    metadata: &cap_std::fs::Metadata,
    entry: &cockpit_git::TrackedProfileEntry,
) -> bool {
    if metadata.len() != u64::from(entry.size) {
        return false;
    }
    #[cfg(unix)]
    {
        use cap_std::fs::MetadataExt;
        if entry.changed.0 != 0
            && (metadata.ctime() as u64, metadata.ctime_nsec() as u32) != entry.changed
        {
            return false;
        }
    }
    metadata
        .modified()
        .ok()
        .and_then(|time| time.into_std().duration_since(UNIX_EPOCH).ok())
        .is_some_and(|time| (time.as_secs(), time.subsec_nanos()) == entry.modified)
}

fn profile_inventory_error(root: &Path, error: impl std::fmt::Display) -> ObserverError {
    ObserverError::State {
        path: root.into(),
        message: format!("repository profile inventory unavailable: {error}"),
    }
}

fn profile_root(root: &Path) -> Result<PathBuf, ObserverError> {
    fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })
}

fn require_snapshot_root(root: &Path, snapshot: &RepositorySnapshot) -> Result<(), ObserverError> {
    if root != profile_root(&snapshot.root)? {
        return Err(ObserverError::SnapshotRootMismatch);
    }
    Ok(())
}

fn discover_profile_git(root: &Path) -> Result<cockpit_git::GitRepository, ObserverError> {
    cockpit_git::with_read_only_observation(|| cockpit_git::GitRepository::discover(root))
        .map_err(|error| profile_inventory_error(root, error))
}

pub fn observe(
    root: &Path,
    snapshot: &RepositorySnapshot,
) -> Result<RepositoryObservation, ObserverError> {
    observe_with_profile_root(root, snapshot).map(|(observation, _)| observation)
}

pub(super) fn observe_with_profile_root(
    root: &Path,
    snapshot: &RepositorySnapshot,
) -> Result<(RepositoryObservation, legacy_closeout_source::PinnedRoot), ObserverError> {
    let root = profile_root(root)?;
    require_snapshot_root(&root, snapshot)?;
    let (_, observation, inputs) = observe_project_profile_inputs(&root)?;
    Ok((observation, inputs.pinned))
}

pub fn observe_project_profile(
    path: &Path,
) -> Result<(PathBuf, RepositoryObservation, BTreeSet<String>), ObserverError> {
    let (root, observation, inputs) = observe_project_profile_inputs(path)?;
    Ok((root, observation, inputs.changed_paths))
}

fn observe_project_profile_inputs(
    path: &Path,
) -> Result<(PathBuf, RepositoryObservation, ProfileInputs), ObserverError> {
    let git = discover_profile_git(path)?;
    let root = profile_root(git.root())?;
    let inputs = ProfileInputs::read(&git, &root)?;
    let observation =
        read_reusable_profile(&root, &inputs).unwrap_or_else(|| project_observation(&inputs));
    Ok((root, observation, inputs))
}

pub fn observe_attached_profile(root: &Path) -> Result<Option<AttachedProfile>, ObserverError> {
    let root = profile_root(root)?;
    let storage = super::repository_attachment::LinkedAttachmentDirectory::open(&root)?;
    let Some(ai) = storage.ai()? else {
        return Ok(None);
    };
    let display = root.join(".ai");
    let Some(bytes) =
        super::repository_attachment::read_attachment_artifact(&ai, &display, "project.json")?
    else {
        return Ok(None);
    };
    let profile =
        serde_json::from_slice(&bytes).map_err(|error| profile_inventory_error(&root, error))?;
    storage.pinned.require_current()?;
    Ok(Some(profile))
}

pub(super) fn observe_initial_profile(
    git: &cockpit_git::GitRepository,
    root: &Path,
) -> Result<RepositoryObservation, ObserverError> {
    ProfileInputs::read(git, root).map(|inputs| project_observation(&inputs))
}

fn project_observation(inputs: &ProfileInputs) -> RepositoryObservation {
    let mut languages = Vec::new();
    let mut build_systems = Vec::new();
    let mut test_roots = Vec::new();
    let mut quality_commands = Vec::new();
    let mut ci_surfaces = Vec::new();
    let mut critical_domains = Vec::<String>::new();
    for path in &inputs.paths {
        let language = match Path::new(path)
            .extension()
            .and_then(|extension| extension.to_str())
        {
            Some("rs") => Some(LanguageSignal::Rust),
            Some("py") => Some(LanguageSignal::Python),
            Some("js") | Some("jsx") => Some(LanguageSignal::JavaScript),
            Some("ts") | Some("tsx") => Some(LanguageSignal::TypeScript),
            Some("go") => Some(LanguageSignal::Go),
            _ => None,
        };
        if let Some(language) = language
            && !languages.contains(&language)
        {
            languages.push(language);
        }
        if test_roots.is_empty() && (path.starts_with("tests/") || path == "tests") {
            test_roots.push("tests/**".into());
        }
        if path.starts_with(".github/workflows/") {
            ci_surfaces.push(path.clone());
        }
        for (needle, domain) in [
            ("security", "security"),
            ("payment", "payment"),
            ("auth", "identity"),
            ("production", "production"),
            ("release", "release"),
        ] {
            if path.contains(needle) && !critical_domains.iter().any(|value| value == domain) {
                critical_domains.push(domain.into());
            }
        }
        if path == "Cargo.toml" {
            build_systems.push(BuildSystem::Cargo);
            quality_commands.push(QualityCommand {
                program: "cargo".into(),
                args: vec!["test".into(), "--workspace".into()],
                state: "detected".into(),
            });
        } else if path == "package.json" {
            build_systems.push(BuildSystem::Npm);
        } else if path == "pyproject.toml" {
            build_systems.push(BuildSystem::Poetry);
        } else if path == "go.mod" {
            build_systems.push(BuildSystem::Go);
        } else if path == "Makefile" {
            build_systems.push(BuildSystem::Make);
        }
    }
    languages.sort_by_key(|value| format!("{value:?}"));
    languages.dedup();
    build_systems.sort_by_key(|value| format!("{value:?}"));
    build_systems.dedup();
    test_roots.sort();
    test_roots.dedup();
    ci_surfaces.sort();
    ci_surfaces.dedup();
    critical_domains.sort();
    critical_domains.dedup();
    RepositoryObservation {
        snapshot_digest: inputs.cache_key.clone(),
        languages,
        build_systems,
        test_roots,
        quality_commands,
        ci_surfaces,
        critical_domains,
        dependency_fingerprint: inputs.configuration_digest.clone(),
        files_read: inputs.configuration_reads,
        skipped_configuration: inputs.skipped_configuration.clone(),
        cache_hit: false,
    }
}

fn read_reusable_profile(root: &Path, inputs: &ProfileInputs) -> Option<RepositoryObservation> {
    if inputs.working_changes || !inputs.skipped_configuration.is_empty() {
        return None;
    }
    let storage = super::repository_attachment::LinkedAttachmentDirectory::open(root).ok()?;
    let ai = storage.ai().ok()??;
    let decisions_path = root.join(".ai/decisions");
    let decisions = open_cap_directory_nofollow_strict(&ai, "decisions", &decisions_path).ok()?;
    let name = "observer-snapshot.json";
    let bytes = legacy_closeout_source::read_regular_cap_bounded(
        &decisions,
        name,
        &decisions_path.join(name),
        PROFILE_CONFIGURATION_LIMIT,
    )
    .ok()?;
    let mut observation: RepositoryObservation = serde_json::from_slice(&bytes).ok()?;
    if observation.snapshot_digest != inputs.cache_key
        || observation.dependency_fingerprint != inputs.configuration_digest
    {
        return None;
    }
    storage.pinned.require_current().ok()?;
    observation.cache_hit = true;
    Some(observation)
}

pub fn observe_cached(
    root: &Path,
    snapshot: &RepositorySnapshot,
) -> Result<RepositoryObservation, ObserverError> {
    let root = profile_root(root)?;
    require_snapshot_root(&root, snapshot)?;
    let git = discover_profile_git(&root)?;
    let inputs = ProfileInputs::read(&git, &root)?;
    if let Some(observation) = read_reusable_profile(&root, &inputs) {
        return Ok(observation);
    }
    let observation = project_observation(&inputs);
    if !inputs.working_changes
        && inputs.skipped_configuration.is_empty()
        && let Ok(storage) = super::repository_attachment::LinkedAttachmentDirectory::open(&root)
        && let Ok(Some(ai)) = storage.ai()
        && let Ok(metadata) = ai.symlink_metadata("cockpit.toml")
        && metadata.file_type().is_file()
    {
        let decisions_path = root.join(".ai/decisions");
        if let Ok(decisions) = open_cap_directory_nofollow_strict(&ai, "decisions", &decisions_path)
        {
            let name = "observer-snapshot.json";
            let bytes = serde_json::to_vec_pretty(&observation)
                .map_err(|error| profile_inventory_error(&root, error))?;
            storage.pinned.require_current()?;
            crate::evidence_store::atomic_replace_cap_strict(
                &decisions,
                name,
                &decisions_path.join(name),
                &bytes,
            )?;
        }
    }
    Ok(observation)
}

pub fn classify_evolution(
    profile: &cockpit_protocol::ProjectProfile,
    observation: &RepositoryObservation,
    snapshot: &RepositorySnapshot,
) -> Vec<EvolutionEvent> {
    classify_profile_evolution(profile, observation, &snapshot.changed_paths)
}

pub fn classify_profile_evolution<'a>(
    _profile: &cockpit_protocol::ProjectProfile,
    observation: &RepositoryObservation,
    changed_paths: impl IntoIterator<Item = &'a String>,
) -> Vec<EvolutionEvent> {
    changed_paths
        .into_iter()
        .map(|path| {
            let normalized = path.replace('\\', "/");
            let is_governance = normalized.starts_with(".github/")
                || normalized.contains("security")
                || normalized.contains("release")
                || normalized.contains("branch-protection")
                || normalized.contains("production");
            let is_known_test = observation.test_roots.iter().any(|root| {
                root.strip_suffix("/**")
                    .is_some_and(|prefix| normalized.starts_with(&format!("{prefix}/")))
            });
            let is_new_capability = normalized.contains("playwright")
                || normalized.contains("cypress")
                || normalized.contains("nextest")
                || normalized.ends_with("playwright.config.ts")
                || normalized.ends_with("playwright.config.js");
            if is_governance {
                EvolutionEvent {
                    class: EvolutionClass::L3,
                    event_type: "governance_change".into(),
                    path: normalized,
                    action: "needs_human_decision".into(),
                }
            } else if is_new_capability {
                EvolutionEvent {
                    class: EvolutionClass::L2,
                    event_type: "new_test_framework".into(),
                    path: normalized,
                    action: "needs_confirmation".into(),
                }
            } else if is_known_test {
                EvolutionEvent {
                    class: EvolutionClass::L1,
                    event_type: "new_test".into(),
                    path: normalized,
                    action: "auto_absorb".into(),
                }
            } else {
                EvolutionEvent {
                    class: EvolutionClass::L0,
                    event_type: "content_change".into(),
                    path: normalized,
                    action: "auto_absorb".into(),
                }
            }
        })
        .collect()
}

pub fn profile_update_proposal(
    profile: &cockpit_protocol::ProjectProfile,
    events: &[EvolutionEvent],
) -> Option<ProfileUpdateProposal> {
    let candidate = events
        .iter()
        .find(|event| matches!(&event.class, EvolutionClass::L2 | EvolutionClass::L3))?;
    Some(ProfileUpdateProposal {
        from_profile_version: profile.profile_version,
        candidate: candidate.path.clone(),
        reason: candidate.event_type.clone(),
        requires_human_confirmation: true,
    })
}

pub fn confirm_profile_update(
    root: &Path,
    program: &str,
    args: &[String],
) -> Result<AttachedProfile, ObserverError> {
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let project_path = root.join(".ai/project.json");
    let current: AttachedProfile = read_json(&project_path).and_then(|value| {
        serde_json::from_value(value).map_err(|error| ObserverError::State {
            path: project_path.clone(),
            message: error.to_string(),
        })
    })?;
    let mut tests = current.tests.clone();
    let candidate = QualityCommand {
        program: program.into(),
        args: args.to_vec(),
        state: "verified".into(),
    };
    if !tests.contains(&candidate) {
        tests.push(candidate);
    }
    tests.sort_by(|left, right| {
        (left.program.as_str(), &left.args).cmp(&(right.program.as_str(), &right.args))
    });
    let profile_version = current.profile_version + 1;
    let profile = cockpit_protocol::ProjectProfile {
        profile_version,
        repository_id: current.repository_id.clone(),
        tests: tests.clone(),
        build_systems: current.build_systems.clone(),
    };
    let profile_digest =
        cockpit_protocol::digest_json(&profile).map_err(|error| ObserverError::State {
            path: project_path.clone(),
            message: error.to_string(),
        })?;
    let updated = AttachedProfile {
        profile_version,
        repository_id: current.repository_id,
        repository_schema_version: current.repository_schema_version,
        state: "calibrated".into(),
        profile_digest: Some(profile_digest.clone()),
        tests,
        build_systems: current.build_systems,
    };
    let value = serde_json::to_value(&updated).map_err(|error| ObserverError::State {
        path: project_path.clone(),
        message: error.to_string(),
    })?;
    atomic_json(&project_path, &value)?;
    let decision = serde_json::json!({
        "kind": "project_profile_confirmation",
        "profileVersion": profile_version,
        "profileDigest": profile_digest,
        "candidate": {"program": program, "args": args},
        "state": "confirmed",
        "createdAt": now(),
    });
    atomic_json(
        &root
            .join(".ai/decisions")
            .join(format!("profile-v{profile_version}.json")),
        &decision,
    )?;
    Ok(updated)
}
