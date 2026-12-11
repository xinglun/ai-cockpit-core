use super::*;
use crate::parallel_slot_rule::{may_release_parallel_slot, parallel_slot_obstacle};

#[path = "parallel_slot_leases/admission_rule.rs"]
mod admission_rule;
#[path = "parallel_slot_leases/quarantine_rule.rs"]
mod quarantine_rule;
use admission_rule::{admit_parallel_with_holder, permit_parallel_scope_change};
use quarantine_rule::{
    allow_archive_slot_inventory, exact_healthy_slot_release, slot_inventory_is_complete,
};

enum ParallelSlotObstacle {
    CapacityMismatch,
    AlreadyOwned,
    None,
}

pub(crate) fn parallel_state_root(root: &Path) -> PathBuf {
    root.join(".ai/parallel")
}

pub(crate) fn parallel_leases_root(root: &Path) -> PathBuf {
    parallel_state_root(root).join("leases")
}

pub(crate) fn ensure_parallel_directories(root: &Path) -> Result<PathBuf, ObserverError> {
    let state = parallel_state_root(root);
    let leases = parallel_leases_root(root);
    for path in [&state, &leases] {
        match fs::symlink_metadata(path) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                return Err(ObserverError::State {
                    path: path.clone(),
                    message: "parallel state path must not be a symlink".into(),
                });
            }
            Ok(metadata) if !metadata.is_dir() => {
                return Err(ObserverError::State {
                    path: path.clone(),
                    message: "parallel state path must be a directory".into(),
                });
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                fs::create_dir_all(path).map_err(|source| ObserverError::Read {
                    path: path.clone(),
                    source,
                })?;
            }
            Err(source) => {
                return Err(ObserverError::Read {
                    path: path.clone(),
                    source,
                });
            }
        }
    }
    for path in [&state, &leases] {
        let metadata = fs::symlink_metadata(path).map_err(|source| ObserverError::Read {
            path: path.clone(),
            source,
        })?;
        if metadata.file_type().is_symlink() || !metadata.is_dir() {
            return Err(ObserverError::State {
                path: path.clone(),
                message: "parallel state path must be a non-symlink directory".into(),
            });
        }
    }
    Ok(leases)
}

pub(crate) fn slot_lease_path(root: &Path, slot_id: u32) -> PathBuf {
    parallel_leases_root(root).join(format!("slot-{slot_id}.json"))
}

pub(crate) fn parallel_slot_lease_id() -> String {
    let sequence = NEXT_ATOMIC_WRITE_ID.fetch_add(1, Ordering::Relaxed);
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    format!("{}-{timestamp}-{sequence}", std::process::id())
}

pub(crate) fn publish_parallel_slot_lease(
    path: &Path,
    bytes: &[u8],
    require_current_authority: impl FnOnce() -> Result<(), ObserverError>,
) -> Result<bool, ObserverError> {
    let sequence = NEXT_ATOMIC_WRITE_ID.fetch_add(1, Ordering::Relaxed);
    let temporary = path.with_extension(format!("tmp-{}-{sequence}", std::process::id()));
    let result = (|| {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
            .map_err(|source| ObserverError::Read {
                path: temporary.clone(),
                source,
            })?;
        file.write_all(bytes)
            .and_then(|()| file.sync_all())
            .map_err(|source| ObserverError::Read {
                path: temporary.clone(),
                source,
            })?;
        drop(file);
        require_current_authority()?;
        match fs::hard_link(&temporary, path) {
            Ok(()) => Ok(true),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
            Err(source) => Err(ObserverError::Read {
                path: path.into(),
                source,
            }),
        }
    })();
    let cleanup = fs::remove_file(&temporary);
    match cleanup {
        Ok(()) => result,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => result,
        Err(source) => match result {
            Ok(_) => Err(ObserverError::Read {
                path: temporary,
                source,
            }),
            Err(error) => Err(error),
        },
    }
}

pub(crate) fn read_parallel_slot_lease(path: &Path) -> Result<ParallelSlotLease, ObserverError> {
    if !is_regular_non_symlink(path)? {
        return Err(ObserverError::State {
            path: path.into(),
            message: "parallel slot lease must be a regular non-symlink file".into(),
        });
    }
    let value = read_json(path)?;
    let lease: ParallelSlotLease =
        serde_json::from_value(value).map_err(|error| ObserverError::State {
            path: path.into(),
            message: format!("invalid parallel slot lease: {error}"),
        })?;
    if lease.schema_version != PARALLEL_SLOT_LEASE_SCHEMA_VERSION
        || lease.work_item_id.trim().is_empty()
        || lease.lease_id.trim().is_empty()
        || lease.max_workers == 0
        || lease.slot_id >= lease.max_workers
    {
        return Err(ObserverError::State {
            path: path.into(),
            message: "invalid parallel slot lease identity or capacity".into(),
        });
    }
    Ok(lease)
}

fn lock_parallel_slot_store(leases: &Path) -> Result<fs::File, ObserverError> {
    let path = leases.join(".lock");
    crate::coordination_store::lock_state_file(&path).map_err(|error| ObserverError::State {
        path,
        message: format!(
            "parallel slot inventory unavailable; retry acquisition or release: {error}"
        ),
    })
}

pub fn acquire_parallel_slot(
    root: &Path,
    work_item_id: &str,
) -> Result<ParallelSlotLease, ObserverError> {
    acquire_parallel_slot_internal(root, work_item_id, None, None)
}

pub fn acquire_parallel_slot_with_caller(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
) -> Result<ParallelSlotLease, ObserverError> {
    acquire_parallel_slot_internal(root, work_item_id, Some(runtime), caller)
}

fn acquire_parallel_slot_internal(
    root: &Path,
    work_item_id: &str,
    runtime: Option<&RuntimeContext>,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
) -> Result<ParallelSlotLease, ObserverError> {
    validate_work_item_id(work_item_id)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let _lifecycle_lock = crate::lifecycle_lock_guard::acquire_for(
        &root,
        work_item_id,
        crate::lifecycle_lock_guard::WriterPurpose::ParallelCoordination,
    )?;
    let authority_deadline = crate::task_authorization::require_parallel_reservation_authority(
        &root,
        work_item_id,
        runtime,
        caller,
    )?;
    crate::contract_amendment::read_work_item_contract_amendments(&root, work_item_id)?;
    let boundary =
        read_contract_boundary(&root, work_item_id)?.ok_or_else(|| ObserverError::State {
            path: root
                .join(".ai/work-items/active")
                .join(format!("{work_item_id}.contract.json")),
            message:
                "concurrency boundary is not declared; parallel slot acquisition is serialized"
                    .into(),
        })?;
    let intelligence =
        read_work_item_intelligence(&root, work_item_id)?.ok_or_else(|| ObserverError::State {
            path: root
                .join(".ai/work-items/active")
                .join(format!("{work_item_id}.intelligence.json")),
            message: "parallel compatibility declaration is missing".into(),
        })?;
    if !intelligence.parallelizable {
        return Err(ObserverError::State {
            path: root.join(".ai/work-items/active"),
            message: "Work Item is not declared parallelizable".into(),
        });
    }
    for referenced in &intelligence.conflicts_with {
        validate_work_item_id(referenced)?;
    }
    for dependency in &intelligence.depends_on {
        validate_work_item_id(dependency)?;
        if parallel_dependency_state(&root, dependency) != ParallelDependencyState::Completed {
            return Err(ObserverError::State {
                path: root.join(".ai/work-items"),
                message: format!(
                    "parallel_slot_dependency_unresolved: {dependency}; inspect and complete the dependency or revise the current Work Item's declared dependency"
                ),
            });
        }
    }
    let leases = ensure_parallel_directories(&root)?;
    let _slot_lock = lock_parallel_slot_store(&leases)?;
    let inventory = read_parallel_slot_inventory(&root, &leases)?;
    for existing in &inventory {
        let message = match parallel_slot_obstacle!(
            existing.max_workers,
            boundary.max_workers,
            existing.work_item_id == work_item_id
        ) {
            ParallelSlotObstacle::CapacityMismatch => {
                Some("parallel slot lease capacity conflicts with Contract")
            }
            ParallelSlotObstacle::AlreadyOwned => Some("Work Item already owns a parallel slot"),
            ParallelSlotObstacle::None => None,
        };
        if let Some(message) = message {
            return Err(ObserverError::State {
                path: slot_lease_path(&root, existing.slot_id),
                message: message.into(),
            });
        }
        let holder = &existing.work_item_id;
        let holder_boundary = read_contract_boundary(&root, holder).ok().flatten();
        let holder_intelligence = read_work_item_intelligence(&root, holder).ok().flatten();
        let disjoint = holder_boundary.as_ref().is_some_and(|other| {
            concurrency_boundary_relation(&root, &boundary, other).0 == ScopeRelation::Disjoint
        });
        let reviewed = holder_intelligence.as_ref().is_some_and(|other| {
            other.parallelizable
                && other
                    .depends_on
                    .iter()
                    .chain(&other.conflicts_with)
                    .all(|id| validate_work_item_id(id).is_ok())
        });
        let no_declared_conflict = holder_intelligence.as_ref().is_some_and(|other| {
            !intelligence.conflicts_with.contains(holder)
                && !other.conflicts_with.iter().any(|id| id == work_item_id)
                && !other.depends_on.iter().any(|id| id == work_item_id)
        });
        if !admit_parallel_with_holder!(reviewed, disjoint, no_declared_conflict) {
            return Err(ObserverError::State {
                path: slot_lease_path(&root, existing.slot_id),
                message: format!(
                    "parallel_slot_holder_conflict_or_unknown: {holder}; inspect the precise holder and wait for exact release or revise the waiting Work Item"
                ),
            });
        }
    }
    let slot_id = (0..boundary.max_workers)
        .zip(
            inventory
                .iter()
                .map(|lease| lease.slot_id)
                .chain(std::iter::repeat(u32::MAX)),
        )
        .find_map(|(candidate, occupied)| (candidate != occupied).then_some(candidate))
        .ok_or_else(|| ObserverError::State {
            path: leases,
            message: "no parallel slots available".into(),
        })?;
    let lease = ParallelSlotLease {
        schema_version: PARALLEL_SLOT_LEASE_SCHEMA_VERSION,
        repository_id: repository_id(&root).to_string(),
        work_item_id: work_item_id.into(),
        slot_id,
        lease_id: parallel_slot_lease_id(),
        max_workers: boundary.max_workers,
        acquired_at: now(),
    };
    let path = slot_lease_path(&root, slot_id);
    let bytes = serde_json::to_vec_pretty(&lease).map_err(|error| ObserverError::State {
        path: path.clone(),
        message: error.to_string(),
    })?;
    if !publish_parallel_slot_lease(&path, &bytes, || {
        _lifecycle_lock.require_subject(&root, work_item_id)?;
        crate::task_authorization::require_parallel_reservation_window(&root, authority_deadline)
    })? {
        return Err(ObserverError::State {
            path,
            message: "parallel slot changed during acquisition; reread the inventory and retry"
                .into(),
        });
    }
    Ok(lease)
}

pub fn release_parallel_slot(
    root: &Path,
    work_item_id: &str,
    lease_id: &str,
) -> Result<ParallelSlotLease, ObserverError> {
    validate_work_item_id(work_item_id)?;
    if lease_id.trim().is_empty() {
        return Err(ObserverError::State {
            path: root.join(".ai/parallel/leases"),
            message: "lease id must not be empty".into(),
        });
    }
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let leases = ensure_parallel_directories(&root)?;
    let _slot_lock = lock_parallel_slot_store(&leases)?;
    let inventory = scan_parallel_slot_inventory(&root, &leases)?;
    let mut exact = inventory.healthy.into_iter().filter(|lease| {
        may_release_parallel_slot!(
            lease.work_item_id == work_item_id,
            lease.lease_id == lease_id
        )
    });
    let first = exact.next();
    let duplicate = exact.next().is_some();
    if !exact_healthy_slot_release!(first.is_some(), duplicate) {
        return Err(ObserverError::State {
            path: PathBuf::from(".ai/parallel/leases"),
            message: if duplicate {
                "parallel_slot_release_ambiguous: preserve both records; verify the original exact lease before retrying"
            } else if inventory.quarantined.is_some() {
                "parallel_slot_release_uncertain: no verified exact lease; preserve the records, restore the verified original lease evidence, then retry release"
            } else {
                "matching parallel slot lease not found"
            }
            .into(),
        });
    }
    let lease = first.expect("exact healthy release was validated");
    let path = slot_lease_path(&root, lease.slot_id);
    fs::remove_file(&path).map_err(|source| ObserverError::Read { path, source })?;
    Ok(lease)
}

pub fn list_parallel_slots(root: &Path) -> Result<Vec<ParallelSlotLease>, ObserverError> {
    read_existing_parallel_slot_inventory(root)?.into_healthy()
}

#[derive(Debug, serde::Serialize)]
#[serde(
    tag = "status",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum ParallelSlotObservationStatus {
    Complete,
    Quarantined {
        quarantined_records: usize,
        next_action: &'static str,
    },
}

pub struct ParallelSlotObservation {
    pub observed_leases: Vec<ParallelSlotLease>,
    pub status: ParallelSlotObservationStatus,
}

pub fn observe_parallel_slots(root: &Path) -> Result<ParallelSlotObservation, ObserverError> {
    let inventory = read_existing_parallel_slot_inventory(root)?;
    let status = if slot_inventory_is_complete!(inventory.quarantined_records) {
        ParallelSlotObservationStatus::Complete
    } else {
        ParallelSlotObservationStatus::Quarantined {
            quarantined_records: inventory.quarantined_records,
            next_action: "Preserve quarantined records and restore verified original lease evidence before retrying acquisition or archive.",
        }
    };
    Ok(ParallelSlotObservation {
        observed_leases: inventory.healthy,
        status,
    })
}

pub(crate) fn require_no_parallel_slot_for_scope_change(
    root: &Path,
    work_item_id: &str,
) -> Result<(), ObserverError> {
    let inventory = read_existing_parallel_slot_inventory(root)?;
    let exact_held = inventory
        .healthy
        .iter()
        .any(|lease| lease.work_item_id == work_item_id);
    if permit_parallel_scope_change!(inventory.quarantined.is_none(), exact_held) {
        return Ok(());
    }
    let message = if exact_held {
        "parallel_scope_change_requires_release: pause this Work Item, inspect its exact lease, release it, then retry this Work Item's amendment or declaration"
    } else {
        "parallel_scope_change_owner_unknown: preserve quarantined slot records and restore verified original lease evidence before retrying this scope change"
    };
    Err(ObserverError::State {
        path: parallel_leases_root(root),
        message: message.into(),
    })
}

pub(crate) fn require_no_parallel_slot_for_archive(
    root: &Path,
    work_item_id: &str,
) -> Result<(), ObserverError> {
    let inventory = read_existing_parallel_slot_inventory(root)?;
    let active = inventory
        .healthy
        .iter()
        .find(|lease| lease.work_item_id == work_item_id);
    if allow_archive_slot_inventory!(inventory.quarantined.is_some(), active.is_some()) {
        return Ok(());
    }
    if let Some(lease) = active {
        return Err(ObserverError::State {
            path: slot_lease_path(root, lease.slot_id),
            message: "archive requires releasing the Work Item's active parallel slot".into(),
        });
    }
    Err(ObserverError::State {
        path: PathBuf::from(".ai/parallel/leases"),
        message: "parallel_slot_archive_ownership_unknown: a quarantined slot could belong to this Work Item; preserve it, restore verified original lease evidence, then retry archive".into(),
    })
}

#[derive(Default)]
struct ParallelSlotInventory {
    healthy: Vec<ParallelSlotLease>,
    quarantined: Option<ObserverError>,
    quarantined_records: usize,
}

impl ParallelSlotInventory {
    fn into_healthy(self) -> Result<Vec<ParallelSlotLease>, ObserverError> {
        match self.quarantined {
            Some(error) => Err(error),
            None => Ok(self.healthy),
        }
    }
}

fn read_existing_parallel_slot_inventory(
    root: &Path,
) -> Result<ParallelSlotInventory, ObserverError> {
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let state = parallel_state_root(&root);
    match fs::symlink_metadata(&state) {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            return Err(ObserverError::State {
                path: state,
                message: "parallel state path must not be a symlink".into(),
            });
        }
        Ok(metadata) if !metadata.is_dir() => {
            return Err(ObserverError::State {
                path: state,
                message: "parallel state path must be a directory".into(),
            });
        }
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(ParallelSlotInventory::default());
        }
        Err(source) => {
            return Err(ObserverError::Read {
                path: state,
                source,
            });
        }
    }
    let leases = parallel_leases_root(&root);
    match fs::symlink_metadata(&leases) {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            return Err(ObserverError::State {
                path: leases,
                message: "parallel leases path must not be a symlink".into(),
            });
        }
        Ok(metadata) if !metadata.is_dir() => {
            return Err(ObserverError::State {
                path: leases,
                message: "parallel leases path must be a directory".into(),
            });
        }
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(ParallelSlotInventory::default());
        }
        Err(source) => {
            return Err(ObserverError::Read {
                path: leases,
                source,
            });
        }
    }
    scan_parallel_slot_inventory(&root, &leases)
}

fn read_parallel_slot_inventory(
    root: &Path,
    leases: &Path,
) -> Result<Vec<ParallelSlotLease>, ObserverError> {
    scan_parallel_slot_inventory(root, leases)?.into_healthy()
}

fn scan_parallel_slot_inventory(
    root: &Path,
    leases: &Path,
) -> Result<ParallelSlotInventory, ObserverError> {
    let entries = fs::read_dir(leases).map_err(|source| ObserverError::Read {
        path: leases.to_path_buf(),
        source,
    })?;
    let repository_identity = repository_id(root).to_string();
    let mut result = ParallelSlotInventory::default();
    for entry in entries {
        let entry = entry.map_err(|source| ObserverError::Read {
            path: leases.to_path_buf(),
            source,
        })?;
        let path = entry.path();
        if !path.file_name().is_some_and(|name| {
            name.to_string_lossy().starts_with("slot-") && name.to_string_lossy().ends_with(".json")
        }) {
            continue;
        }
        match read_parallel_slot_lease(&path).and_then(|lease| {
            if lease.repository_id != repository_identity
                || path != slot_lease_path(root, lease.slot_id)
            {
                return Err(ObserverError::State {
                    path,
                    message: "parallel slot lease repository identity or path mismatch".into(),
                });
            }
            Ok(lease)
        }) {
            Ok(lease) => result.healthy.push(lease),
            Err(error) => {
                result.quarantined.get_or_insert(error);
                result.quarantined_records += 1;
            }
        }
    }
    result.healthy.sort_by_key(|lease| lease.slot_id);
    Ok(result)
}

pub(crate) fn sorted_unique(mut values: Vec<String>) -> Vec<String> {
    values.retain(|value| !value.trim().is_empty());
    values.sort();
    values.dedup();
    values
}
