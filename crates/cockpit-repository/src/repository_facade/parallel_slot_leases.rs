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

const LEGACY_OCCUPATION_EXIT: &str = "parallel_slot_legacy_occupation_unsettled: do not mix older Runtime processes; preserve old records, release only the verified exact occupation in its original worktree, then retry";

enum ParallelSlotObstacle {
    CapacityMismatch,
    AlreadyOwned,
    None,
}

#[path = "parallel_slot_leases/shared_admission_rule.rs"]
mod shared_admission;
#[path = "parallel_slot_leases/store.rs"]
mod store;
use store::{SharedSlotRecord, SlotStore, slot_path};

#[cfg(test)]
#[path = "parallel_slot_leases/publication_tests.rs"]
mod publication_tests;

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
    let value = store::read_slot_json(path)?;
    let lease: ParallelSlotLease =
        serde_json::from_value(value).map_err(|error| ObserverError::State {
            path: path.into(),
            message: format!("invalid parallel slot lease: {error}"),
        })?;
    validate_slot_lease(path, &lease)?;
    Ok(lease)
}

fn validate_slot_lease(path: &Path, lease: &ParallelSlotLease) -> Result<(), ObserverError> {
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
    Ok(())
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
    let store = SlotStore::open(&root)?;
    let _slot_lock = store.mutation_lock()?;
    let inventory = scan_parallel_slot_inventory(&root, &store)?.into_healthy()?;
    if !shared_admission::can_start_with_resolved_store!(
        store.shared_exists()?,
        !inventory.iter().any(|entry| entry.legacy_root.is_some())
    ) {
        return Err(ObserverError::State {
            path: store.leases,
            message: LEGACY_OCCUPATION_EXIT.into(),
        });
    }
    for occupied in &inventory {
        let existing = &occupied.lease;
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
                path: occupied.path.clone(),
                message: message.into(),
            });
        }
        let holder = &existing.work_item_id;
        let holder_root = occupied.checked_root(&store);
        let live_boundary = holder_root
            .as_ref()
            .and_then(|root| read_contract_boundary(root, holder).ok().flatten());
        let holder_boundary = match &occupied.shared {
            Some(record) if live_boundary.as_ref() != Some(&record.boundary) => None,
            _ => live_boundary,
        };
        let holder_intelligence = holder_root
            .as_ref()
            .and_then(|root| read_work_item_intelligence(root, holder).ok().flatten());
        let disjoint = holder_boundary
            .as_ref()
            .zip(holder_root.as_ref())
            .is_some_and(|(other, owner_root)| {
                concurrency_boundary_relation(&root, &boundary, other).0 == ScopeRelation::Disjoint
                    && concurrency_boundary_relation(owner_root, &boundary, other).0
                        == ScopeRelation::Disjoint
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
                path: occupied.path.clone(),
                message: format!(
                    "parallel_slot_holder_conflict_or_unknown: {holder}; inspect the precise holder and wait for exact release or revise the waiting Work Item"
                ),
            });
        }
    }
    let occupied: std::collections::BTreeSet<u32> =
        inventory.iter().map(|entry| entry.lease.slot_id).collect();
    let slot_id = (0..boundary.max_workers)
        .find(|id| shared_admission::slot_index_available!(occupied.contains(id)))
        .ok_or_else(|| ObserverError::State {
            path: store.leases.clone(),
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
    let path = slot_path(&store.leases, slot_id);
    let bytes = serde_json::to_vec_pretty(&SharedSlotRecord {
        lease: lease.clone(),
        holder: store.holder.clone(),
        boundary,
    })
    .map_err(|error| ObserverError::State {
        path: path.clone(),
        message: error.to_string(),
    })?;
    commit_parallel_slot_lease(
        &path,
        &bytes,
        || {
            store.require_current()?;
            if !store.shared_exists()? {
                return Err(ObserverError::State {
                    path: store.leases.clone(),
                    message: "parallel slot store disappeared before publication".into(),
                });
            }
            _lifecycle_lock.require_subject(&root, work_item_id)?;
            crate::task_authorization::require_parallel_reservation_window(
                &root,
                authority_deadline,
            )
        },
        || {
            store.require_current()?;
            if !store.shared_exists()? {
                return Err(ObserverError::State {
                    path: store.leases.clone(),
                    message: "parallel slot store disappeared after publication; preserve original records"
                        .into(),
                });
            }
            Ok(())
        },
    )?;
    Ok(lease)
}

fn commit_parallel_slot_lease(
    path: &Path,
    bytes: &[u8],
    before_publication: impl FnOnce() -> Result<(), ObserverError>,
    after_publication: impl FnOnce() -> Result<(), ObserverError>,
) -> Result<(), ObserverError> {
    if !publish_parallel_slot_lease(path, bytes, before_publication)? {
        return Err(ObserverError::State {
            path: path.to_path_buf(),
            message: "parallel slot changed during acquisition; reread the inventory and retry"
                .into(),
        });
    }
    after_publication()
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
    let store = SlotStore::open(&root)?;
    let _slot_lock = store.mutation_lock()?;
    let inventory = scan_parallel_slot_inventory(&root, &store)?;
    let mut exact = inventory.healthy.into_iter().filter(|entry| {
        may_release_parallel_slot!(
            entry.lease.work_item_id.as_str(),
            work_item_id,
            entry.lease.lease_id.as_str(),
            lease_id
        )
    });
    let first = exact.next();
    let duplicate = exact.next().is_some();
    let exact_unambiguous = exact_healthy_slot_release!(first.is_some(), duplicate);
    if !exact_unambiguous {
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
    let entry = first.expect("exact healthy release was validated");
    if !shared_admission::can_release_current_slot!(
        exact_unambiguous,
        entry.checked_root(&store).as_deref() == Some(&root)
    ) {
        return Err(ObserverError::State {
            path: PathBuf::from(".ai/parallel/leases"),
            message: "parallel_slot_release_original_worktree_required: restore the exact original holder and retry; no record was removed".into(),
        });
    }
    store.require_current()?;
    if entry.shared.is_some() && !store.shared_exists()? {
        return Err(ObserverError::State {
            path: store.leases,
            message: "parallel slot store disappeared before exact release".into(),
        });
    }
    fs::remove_file(&entry.path).map_err(|source| ObserverError::Read {
        path: entry.path,
        source,
    })?;
    Ok(entry.lease)
}

pub fn list_parallel_slots(root: &Path) -> Result<Vec<ParallelSlotLease>, ObserverError> {
    let entries = read_existing_parallel_slot_inventory(root)?.into_healthy()?;
    if entries.iter().any(|entry| entry.legacy_root.is_some()) {
        return Err(ObserverError::State {
            path: PathBuf::from(".ai/parallel/leases"),
            message: LEGACY_OCCUPATION_EXIT.into(),
        });
    }
    Ok(entries.into_iter().map(|entry| entry.lease).collect())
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
    let legacy_count = inventory
        .healthy
        .iter()
        .filter(|entry| entry.legacy_root.is_some())
        .count();
    let status = if slot_inventory_is_complete!(inventory.quarantined_records, legacy_count) {
        ParallelSlotObservationStatus::Complete
    } else {
        let quarantined_records = inventory
            .quarantined_records
            .checked_add(legacy_count)
            .ok_or_else(|| ObserverError::State {
                path: PathBuf::from(".ai/parallel/leases"),
                message: "parallel_slot_inventory_count_overflow".into(),
            })?;
        ParallelSlotObservationStatus::Quarantined {
            quarantined_records,
            next_action: if legacy_count == 0 {
                "Preserve quarantined records and restore verified original lease evidence before retrying acquisition or archive."
            } else {
                LEGACY_OCCUPATION_EXIT
            },
        }
    };
    Ok(ParallelSlotObservation {
        observed_leases: inventory
            .healthy
            .into_iter()
            .map(|entry| entry.lease)
            .collect(),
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
        .any(|entry| entry.lease.work_item_id == work_item_id);
    if permit_parallel_scope_change!(inventory.quarantined.is_none(), exact_held) {
        return Ok(());
    }
    let message = if exact_held {
        "parallel_scope_change_requires_release: pause this Work Item, inspect its exact lease, release it, then retry this Work Item's amendment or declaration"
    } else {
        "parallel_scope_change_owner_unknown: preserve quarantined slot records and restore verified original lease evidence before retrying this scope change"
    };
    Err(ObserverError::State {
        path: PathBuf::from(".ai/parallel/leases"),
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
        .find(|entry| entry.lease.work_item_id == work_item_id);
    if allow_archive_slot_inventory!(inventory.quarantined.is_some(), active.is_some()) {
        return Ok(());
    }
    if let Some(lease) = active {
        return Err(ObserverError::State {
            path: lease.path.clone(),
            message: "archive requires releasing the Work Item's active parallel slot".into(),
        });
    }
    Err(ObserverError::State {
        path: PathBuf::from(".ai/parallel/leases"),
        message: "parallel_slot_archive_ownership_unknown: a quarantined slot could belong to this Work Item; preserve it, restore verified original lease evidence, then retry archive".into(),
    })
}

struct OccupiedSlot {
    lease: ParallelSlotLease,
    path: PathBuf,
    legacy_root: Option<PathBuf>,
    shared: Option<SharedSlotRecord>,
}

impl OccupiedSlot {
    fn checked_root(&self, store: &SlotStore) -> Option<PathBuf> {
        match &self.shared {
            Some(record) => store.rechecked_holder_root(&record.holder),
            None => self.legacy_root.clone(),
        }
    }
}

#[derive(Default)]
struct ParallelSlotInventory {
    healthy: Vec<OccupiedSlot>,
    quarantined: Option<ObserverError>,
    quarantined_records: usize,
}

impl ParallelSlotInventory {
    fn into_healthy(self) -> Result<Vec<OccupiedSlot>, ObserverError> {
        match self.quarantined {
            Some(error) => Err(error),
            None => Ok(self.healthy),
        }
    }

    fn quarantine(&mut self, error: ObserverError) {
        self.quarantined.get_or_insert(error);
        self.quarantined_records += 1;
    }
}

fn read_existing_parallel_slot_inventory(
    root: &Path,
) -> Result<ParallelSlotInventory, ObserverError> {
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let store = SlotStore::open(&root)?;
    scan_parallel_slot_inventory(&root, &store)
}

fn scan_parallel_slot_inventory(
    root: &Path,
    store: &SlotStore,
) -> Result<ParallelSlotInventory, ObserverError> {
    let repository = repository_id(root).to_string();
    let mut result = ParallelSlotInventory::default();
    if store.shared_exists()? {
        scan_slot_directory(store, &store.leases, None, &repository, &mut result)?;
    }
    match store.own_legacy_location() {
        Ok(Some(leases)) => {
            scan_slot_directory(store, &leases, Some(root), &repository, &mut result)?
        }
        Ok(None) => {}
        Err(error) => result.quarantine(error),
    }
    match store.legacy_locations() {
        Ok(legacy) => {
            for (holder, leases) in legacy {
                scan_slot_directory(store, &leases, Some(&holder), &repository, &mut result)?;
            }
        }
        Err(error) => result.quarantine(error),
    }
    result.healthy.sort_by_key(|entry| entry.lease.slot_id);
    Ok(result)
}

fn scan_slot_directory(
    store: &SlotStore,
    leases: &Path,
    legacy: Option<&Path>,
    repository: &str,
    result: &mut ParallelSlotInventory,
) -> Result<(), ObserverError> {
    let entries = fs::read_dir(leases).map_err(|source| ObserverError::Read {
        path: leases.into(),
        source,
    })?;
    for entry in entries {
        let entry = entry.map_err(|source| ObserverError::Read {
            path: leases.into(),
            source,
        })?;
        let path = entry.path();
        if !path.file_name().is_some_and(|name| {
            name.to_string_lossy().starts_with("slot-") && name.to_string_lossy().ends_with(".json")
        }) {
            continue;
        }
        let read = || -> Result<OccupiedSlot, ObserverError> {
            let (lease, shared) = if legacy.is_some() {
                (read_parallel_slot_lease(&path)?, None)
            } else {
                let record = store.read_record(&path)?;
                (record.lease.clone(), Some(record))
            };
            if lease.repository_id != repository || path != slot_path(leases, lease.slot_id) {
                return Err(ObserverError::State {
                    path: path.clone(),
                    message: "parallel slot lease repository identity or path mismatch".into(),
                });
            }
            Ok(OccupiedSlot {
                lease,
                path: path.clone(),
                legacy_root: legacy.map(Path::to_path_buf),
                shared,
            })
        };
        match read() {
            Ok(lease) => result.healthy.push(lease),
            Err(error) => result.quarantine(error),
        }
    }
    Ok(())
}

pub(crate) fn sorted_unique(mut values: Vec<String>) -> Vec<String> {
    values.retain(|value| !value.trim().is_empty());
    values.sort();
    values.dedup();
    values
}
