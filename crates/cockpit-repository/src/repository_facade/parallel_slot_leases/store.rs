use super::*;
use cap_std::fs::Dir;
use cockpit_git::{GitRepository, GitTopology};
use std::time::{Duration, Instant};

const MAX_WORKTREE_INVENTORY: usize = 64 * 1024;
const MAX_WORKTREE_COUNT: usize = 64;
const MAX_LEASE_BYTES: u64 = 64 * 1024;
const SLOT_GIT_BUDGET: Duration = Duration::from_secs(4);
const STORE_DIRS: [&str; 3] = [".ai-cockpit", "parallel-slots", "v1"];

#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct SlotHolder {
    root: PathBuf,
    root_identity: [u64; 2],
    git_dir: PathBuf,
    git_identity: [u64; 2],
}

#[derive(serde::Deserialize, serde::Serialize)]
pub(super) struct SharedSlotRecord {
    pub(super) lease: ParallelSlotLease,
    pub(super) holder: SlotHolder,
    pub(super) boundary: ConcurrencyBoundary,
}

pub(super) struct SlotStore {
    git: GitRepository,
    common: PathBuf,
    common_identity: [u64; 2],
    pub(super) holder: SlotHolder,
    pub(super) leases: PathBuf,
}

impl SlotStore {
    pub(super) fn open(root: &Path) -> Result<Self, ObserverError> {
        let (git, topology, holder) = identity(root)?;
        let common = topology.common_dir;
        let common_identity = directory_identity(&common)?;
        let leases = STORE_DIRS
            .iter()
            .fold(common.clone(), |path, name| path.join(name))
            .join("leases");
        Ok(Self {
            git,
            common,
            common_identity,
            holder,
            leases,
        })
    }

    pub(super) fn mutation_lock(&self) -> Result<fs::File, ObserverError> {
        let gate = self.common.join(".ai-cockpit-parallel-slots.lock");
        let lock = crate::coordination_store::lock_state_file(&gate).map_err(|error| {
            state(
                &gate,
                &format!(
                    "parallel slot inventory unavailable; retry acquisition or release: {error}"
                ),
            )
        })?;
        self.require_current()?;
        if self.shared_exists()? {
            return Ok(lock);
        }
        let mut dir = self.common.clone();
        for name in STORE_DIRS.into_iter().chain(["leases"]) {
            dir.push(name);
            if !checked_directory(&dir)? {
                match fs::create_dir(&dir) {
                    Ok(()) => {}
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                    Err(error) => return Err(read_error(&dir, error)),
                }
                if !checked_directory(&dir)? {
                    return Err(state(
                        &dir,
                        "parallel slot store directory disappeared before use",
                    ));
                }
            }
        }
        let marker = self.store_identity_path();
        let bytes = serde_json::to_vec(&directory_identity(&self.leases)?).map_err(|error| {
            state(
                &marker,
                &format!("cannot encode parallel slot store identity: {error}"),
            )
        })?;
        let mut identity = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&marker)
            .map_err(|error| read_error(&marker, error))?;
        identity
            .write_all(&bytes)
            .and_then(|()| identity.sync_all())
            .map_err(|error| read_error(&marker, error))?;
        if !self.shared_exists()? {
            return Err(state(&marker, "parallel slot store was not established"));
        }
        Ok(lock)
    }

    pub(super) fn own_legacy_location(&self) -> Result<Option<PathBuf>, ObserverError> {
        self.legacy_location(&self.holder.root)
    }

    fn legacy_location(&self, root: &Path) -> Result<Option<PathBuf>, ObserverError> {
        let ai = root.join(".ai");
        let legacy = root.join(".ai/parallel");
        let leases = legacy.join("leases");
        if checked_directory(&ai)? && checked_directory(&legacy)? && checked_directory(&leases)? {
            return Ok(Some(leases));
        }
        Ok(None)
    }

    pub(super) fn require_current(&self) -> Result<(), ObserverError> {
        let (_, topology, holder) = identity(&self.holder.root)?;
        self.require_observed_topology(&holder, &topology.common_dir, || {
            directory_identity(&self.common)
        })
    }

    pub(super) fn require_observed_topology(
        &self,
        holder: &SlotHolder,
        common: &Path,
        common_identity: impl FnOnce() -> Result<[u64; 2], ObserverError>,
    ) -> Result<(), ObserverError> {
        if !shared_admission::slot_publication_topology_matches!(
            holder == &self.holder,
            common == self.common,
            common_identity()? == self.common_identity
        ) {
            return Err(state(
                &self.common,
                "parallel_slot_topology_changed: preserve original leases and restore the original worktree before retrying",
            ));
        }
        Ok(())
    }

    fn store_identity_path(&self) -> PathBuf {
        self.common.join(".ai-cockpit-parallel-slots.identity")
    }

    pub(super) fn shared_exists(&self) -> Result<bool, ObserverError> {
        let marker = self.store_identity_path();
        let expected = match fs::symlink_metadata(&marker) {
            Ok(_) => {
                let raw = read_slot_json(&marker)?;
                let identity: [u64; 2] = serde_json::from_value(raw).map_err(|error| {
                    state(
                        &marker,
                        &format!("invalid parallel slot store identity: {error}"),
                    )
                })?;
                Some(identity)
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => return Err(read_error(&marker, error)),
        };
        let unresolved = || {
            state(
                &self.leases,
                "parallel_slot_store_identity_changed: preserve the original store and restore its verified directory before retrying; do not recreate it",
            )
        };
        let mut dir = self.common.clone();
        for name in STORE_DIRS.into_iter().chain(["leases"]) {
            dir.push(name);
            if !checked_directory(&dir)? {
                return if expected.is_some() {
                    Err(unresolved())
                } else {
                    Ok(false)
                };
            }
        }
        match expected {
            Some(identity) if directory_identity(&self.leases)? == identity => Ok(true),
            Some(_) => Err(unresolved()),
            None if fs::read_dir(&self.leases)
                .map_err(|error| read_error(&self.leases, error))?
                .next()
                .is_some() =>
            {
                Err(unresolved())
            }
            None => Ok(false),
        }
    }

    pub(super) fn legacy_locations(&self) -> Result<Vec<(PathBuf, PathBuf)>, ObserverError> {
        let paths =
            cockpit_git::with_observation_deadline(Instant::now() + SLOT_GIT_BUDGET, || {
                self.git
                    .registered_worktree_paths_bounded(MAX_WORKTREE_INVENTORY)
            })
            .map_err(|error| {
                state(
                    &self.common,
                    &format!("parallel_slot_legacy_inventory_unknown: {error}"),
                )
            })?;
        if paths.len() > MAX_WORKTREE_COUNT {
            return Err(state(
                &self.common,
                "parallel_slot_legacy_inventory_unknown: too many registered worktrees to verify",
            ));
        }
        let mut output = Vec::new();
        let mut own = false;
        for other in paths {
            let root = other.canonicalize().map_err(|error| state(&other, &format!("parallel_slot_legacy_inventory_unknown: restore the registered worktree and retry without deleting any occupation: {error}")))?;
            if root == self.holder.root {
                own = true;
            } else if root != self.common {
                let observed = GitRepository::observe_worktree_common_dir(&root).map_err(|error| {
                    state(&root, &format!("parallel_slot_legacy_inventory_unknown: restore the registered worktree and retry without deleting any occupation: {error}"))
                })?;
                if observed != self.common {
                    return Err(state(
                        &root,
                        "parallel_slot_legacy_inventory_unknown: registered worktree identity changed; restore the original worktree and retry without deleting any occupation",
                    ));
                }
                if let Some(leases) = self.legacy_location(&root)? {
                    output.push((root, leases));
                }
            }
        }
        if !own {
            return Err(state(
                &self.common,
                "parallel_slot_legacy_inventory_unknown: caller is not registered in this Git worktree list",
            ));
        }
        Ok(output)
    }

    pub(super) fn rechecked_holder_root(&self, recorded: &SlotHolder) -> Option<PathBuf> {
        if recorded == &self.holder {
            return Some(self.holder.root.clone());
        }
        let (_, topology, current) = identity(&recorded.root).ok()?;
        (current == *recorded && topology.common_dir == self.common).then_some(current.root)
    }

    pub(super) fn read_record(&self, path: &Path) -> Result<SharedSlotRecord, ObserverError> {
        let raw = read_slot_json(path)?;
        let shared: SharedSlotRecord = serde_json::from_value(raw).map_err(|error| {
            state(
                path,
                &format!("invalid shared slot holder evidence: {error}"),
            )
        })?;
        validate_slot_lease(path, &shared.lease)?;
        Ok(shared)
    }
}

pub(super) fn read_slot_json(path: &Path) -> Result<serde_json::Value, ObserverError> {
    let parent_path = path
        .parent()
        .ok_or_else(|| state(path, "parallel slot evidence parent unavailable"))?;
    let parent_dir = parent_path
        .parent()
        .ok_or_else(|| state(path, "parallel slot evidence parent unavailable"))?;
    let parent_leaf = parent_path
        .file_name()
        .and_then(std::ffi::OsStr::to_str)
        .ok_or_else(|| {
            state(
                parent_path,
                "parallel slot directory name is not valid UTF-8",
            )
        })?;
    let root = Dir::open_ambient_dir(parent_dir, cap_std::ambient_authority())
        .map_err(|error| read_error(parent_dir, error))?;
    let dir =
        crate::evidence_store::open_cap_directory_nofollow_strict(&root, parent_leaf, parent_path)?;
    let leaf = path
        .file_name()
        .and_then(std::ffi::OsStr::to_str)
        .ok_or_else(|| state(path, "parallel slot filename is not valid UTF-8"))?;
    let bytes =
        crate::evidence_store::read_cap_file_nofollow_bounded(&dir, leaf, path, MAX_LEASE_BYTES)?;
    serde_json::from_slice(&bytes)
        .map_err(|error| state(path, &format!("invalid parallel slot JSON: {error}")))
}

pub(super) fn slot_path(leases: &Path, id: u32) -> PathBuf {
    leases.join(format!("slot-{id}.json"))
}

fn identity(root: &Path) -> Result<(GitRepository, GitTopology, SlotHolder), ObserverError> {
    if ["GIT_DIR", "GIT_COMMON_DIR", "GIT_WORK_TREE"]
        .into_iter()
        .any(|name| std::env::var_os(name).is_some())
    {
        return Err(state(
            root,
            "parallel_slot_topology_unknown: clear Git topology overrides and retry in the exact managed worktree",
        ));
    }
    let result = cockpit_git::with_observation_deadline(Instant::now() + SLOT_GIT_BUDGET, || {
        cockpit_git::with_read_only_observation(|| {
            let git = GitRepository::discover(root)?;
            let topology = git.topology()?;
            Ok::<_, cockpit_git::GitError>((git, topology))
        })
    })
    .map_err(|error| state(root, &format!("parallel_slot_topology_unknown: {error}")))?;
    let (git, topology) = result;
    if !git.matches_worktree_root(root) || topology.worktree_path != root {
        return Err(state(
            root,
            "parallel_slot_topology_unknown: caller path is not the exact Git worktree",
        ));
    }
    let holder = SlotHolder {
        root: topology.worktree_path.clone(),
        root_identity: directory_identity(root)?,
        git_dir: topology.git_dir.clone(),
        git_identity: directory_identity(&topology.git_dir)?,
    };
    Ok((git, topology, holder))
}

fn directory_identity(path: &Path) -> Result<[u64; 2], ObserverError> {
    let parent = path
        .parent()
        .ok_or_else(|| state(path, "parallel slot directory has no parent"))?;
    let name = path
        .file_name()
        .and_then(std::ffi::OsStr::to_str)
        .ok_or_else(|| state(path, "parallel slot directory name is not valid UTF-8"))?;
    let dir = Dir::open_ambient_dir(parent, cap_std::ambient_authority())
        .map_err(|error| read_error(parent, error))?;
    let dir = crate::evidence_store::open_cap_directory_nofollow_strict(&dir, name, path)?;
    let identity = crate::legacy_closeout_source::directory_identity(path, &dir)?;
    if identity[1] == 0 {
        return Err(state(
            path,
            "parallel slot directory has no stable identity",
        ));
    }
    Ok(identity)
}

fn checked_directory(path: &Path) -> Result<bool, ObserverError> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => {
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt as _;
                if metadata.file_attributes() & 0x400 != 0 {
                    return Err(state(
                        path,
                        "parallel slot store must not follow a reparse point",
                    ));
                }
            }
            if metadata.file_type().is_symlink() || !metadata.is_dir() {
                return Err(state(
                    path,
                    "parallel slot store must be a non-symlink directory",
                ));
            }
            Ok(true)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(read_error(path, error)),
    }
}

fn state(path: &Path, message: &str) -> ObserverError {
    ObserverError::State {
        path: path.into(),
        message: message.into(),
    }
}

fn read_error(path: &Path, source: std::io::Error) -> ObserverError {
    ObserverError::Read {
        path: path.into(),
        source,
    }
}
