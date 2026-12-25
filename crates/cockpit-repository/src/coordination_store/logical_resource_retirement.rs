#[path = "logical_retirement_commit_rule.rs"]
mod commit_rule;

use super::{
    CoordinationError, CoordinationStore, ReservationRecord, lock_state_file_handle,
    valid_component, validate_reservation,
};
use crate::evidence_store::{
    open_cap_directory_nofollow_strict, read_cap_file_nofollow_bounded, sync_cap_directory,
    write_cap_immutable_checked,
};
use crate::legacy_closeout_source::{PinnedRoot, directory_identity};
use crate::logical_retirement::{
    LOGICAL_RETIREMENT_SCHEMA_VERSION, LogicalRetirementDecision, LogicalRetirementSubject,
    LogicalRetirementTrustPort, LogicalRetirementVerificationError, VerifiedLogicalRetirement,
    verify_logical_retirement,
};
use cap_fs_ext::{FollowSymlinks, OpenOptionsFollowExt};
use cap_std::fs::{Dir, OpenOptions};
use cockpit_core::Digest;
use cockpit_protocol::{ResourceReservation, WorktreeRegistration};
use commit_rule::{logical_retirement_commit_route, may_assign_unmarked_logical_identity};
use serde::Serialize;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_STATE_RECORD_BYTES: u64 = 256 * 1024;

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogicalResourceRetirementReceipt {
    schema_version: u32,
    disposition: LogicalRetirementDecision,
    physical_stop: &'static str,
    subject: LogicalRetirementSubject,
    proof_digest: Digest,
    signed_proof_json: String,
}

impl LogicalResourceRetirementReceipt {
    pub fn subject(&self) -> &LogicalRetirementSubject {
        &self.subject
    }

    pub fn proof_digest(&self) -> &Digest {
        &self.proof_digest
    }

    pub fn signed_proof_json(&self) -> &str {
        &self.signed_proof_json
    }
}

impl CoordinationStore {
    pub fn plan_logical_resource_retirement(
        &self,
        reservation_id: &str,
        logical_resource_id: &str,
    ) -> Result<LogicalRetirementSubject, CoordinationError> {
        self.runtime.validate_candidate()?;
        let pinned = RetirementStore::open(self)?;
        self.logical_retirement_subject(&pinned, reservation_id, logical_resource_id)
    }

    pub fn apply_logical_resource_retirement(
        &self,
        host: Option<&dyn LogicalRetirementTrustPort>,
        reservation_id: &str,
        logical_resource_id: &str,
        signed_proof: &[u8],
    ) -> Result<LogicalResourceRetirementReceipt, CoordinationError> {
        let host = host.ok_or_else(|| {
            retirement_error(LogicalRetirementVerificationError::ConfirmationUnavailable)
        })?;
        let expected =
            self.plan_logical_resource_retirement(reservation_id, logical_resource_id)?;
        let verified = verify_logical_retirement(Some(host), &expected, signed_proof, unix_now()?)
            .map_err(retirement_error)?;
        self.record_verified_logical_resource_retirement(
            reservation_id,
            logical_resource_id,
            verified,
        )
    }

    fn record_verified_logical_resource_retirement(
        &self,
        reservation_id: &str,
        logical_resource_id: &str,
        verified: VerifiedLogicalRetirement,
    ) -> Result<LogicalResourceRetirementReceipt, CoordinationError> {
        let pinned = RetirementStore::open(self)?;
        let _lock = pinned.lock_existing_store()?;
        let current =
            self.logical_retirement_subject(&pinned, reservation_id, logical_resource_id)?;
        let exact_subject = &current == verified.subject();
        if !exact_subject {
            return Err(retirement_error(
                LogicalRetirementVerificationError::BindingMismatch,
            ));
        }
        let freshness = verified.require_current_at(unix_now()?);
        let current_proof = freshness.is_ok();
        freshness.map_err(retirement_error)?;
        let record = LogicalResourceRetirementReceipt {
            schema_version: LOGICAL_RETIREMENT_SCHEMA_VERSION,
            disposition: LogicalRetirementDecision::LogicalOnly,
            physical_stop: "unknown",
            subject: current,
            proof_digest: verified.proof_digest().clone(),
            signed_proof_json: String::from_utf8(verified.canonical_proof_bytes().to_vec())
                .map_err(retirement_error)?,
        };
        let bytes = serde_json::to_vec(&record).map_err(retirement_error)?;
        let name = logical_marker_name(record.subject.repository_id(), logical_resource_id)?;
        let receipts = pinned.store.directory().map_err(retirement_error)?;
        let receipt_path = pinned.path.join(&name);
        let require_current = || {
            pinned.require_current()?;
            if self.logical_retirement_subject(&pinned, reservation_id, logical_resource_id)?
                != record.subject
            {
                return Err(retirement_error(
                    LogicalRetirementVerificationError::BindingMismatch,
                ));
            }
            verified
                .require_current_at(unix_now()?)
                .map_err(retirement_error)
        };
        let existing = match receipts.symlink_metadata(&name) {
            Ok(_) => Some(
                read_cap_file_nofollow_bounded(&receipts, &name, &receipt_path, bytes.len() as u64)
                    .map_err(retirement_error)?,
            ),
            Err(error) if error.kind() == ErrorKind::NotFound => None,
            Err(source) => {
                return Err(CoordinationError::Io {
                    path: receipt_path,
                    source,
                });
            }
        };
        let (write, replay) = logical_retirement_commit_route!(
            &record.subject,
            verified.subject(),
            current_proof,
            existing.as_deref(),
            bytes.as_slice()
        );
        if write {
            write_cap_immutable_checked(&receipts, &name, &receipt_path, &bytes, || {
                require_current().map_err(|error| crate::ObserverError::State {
                    path: receipt_path.clone(),
                    message: error.to_string(),
                })
            })
            .map_err(retirement_error)?;
        } else if replay {
            require_current()?;
            sync_cap_directory(&receipts, &pinned.path).map_err(retirement_error)?;
        } else {
            return Err(retirement_error(
                "logical retirement receipt differs from existing evidence",
            ));
        }
        pinned.require_current()?;
        Ok(record)
    }

    pub(super) fn require_unmarked_logical_claims(
        &self,
        reservation: &ResourceReservation,
    ) -> Result<(), CoordinationError> {
        let pinned = RetirementStore::open(self)?;
        let directory = pinned.store.directory().map_err(retirement_error)?;
        let mut checked = std::collections::BTreeSet::new();
        for claim in &reservation.resources {
            if !checked.insert(claim.resource_id.as_str()) {
                continue;
            }
            let name = logical_marker_name(&reservation.repository_id, &claim.resource_id)?;
            let metadata = directory.symlink_metadata(&name);
            let exists = match &metadata {
                Ok(_) => Some(true),
                Err(error) if error.kind() == ErrorKind::NotFound => Some(false),
                Err(_) => None,
            };
            if !may_assign_unmarked_logical_identity!(exists) {
                return match metadata {
                    Ok(_) => Err(retirement_error(format!(
                        "logical_resource_retirement_marker_requires_review: {}",
                        claim.resource_id
                    ))),
                    Err(source) => Err(CoordinationError::Io {
                        path: pinned.path.join(&name),
                        source,
                    }),
                };
            }
        }
        pinned.require_current()
    }

    fn logical_retirement_subject(
        &self,
        pinned: &RetirementStore,
        reservation_id: &str,
        logical_resource_id: &str,
    ) -> Result<LogicalRetirementSubject, CoordinationError> {
        if !valid_component(reservation_id) {
            return Err(retirement_error(
                LogicalRetirementVerificationError::BindingMismatch,
            ));
        }
        let base = pinned.store.directory().map_err(retirement_error)?;
        let record = read_state_record::<ReservationRecord>(
            &base,
            &pinned.path,
            "reservations",
            reservation_id,
        )?;
        let ReservationRecord::Live(reservation) = record else {
            return Err(retirement_error(
                LogicalRetirementVerificationError::BindingMismatch,
            ));
        };
        validate_reservation(&reservation)?;
        if reservation.reservation_id != reservation_id {
            return Err(retirement_error(
                LogicalRetirementVerificationError::BindingMismatch,
            ));
        }
        let work_item_id = &reservation.work_item_id;
        let registration = read_state_record::<WorktreeRegistration>(
            &base,
            &pinned.path,
            "registrations",
            work_item_id,
        )?;
        self.validate_registration_facts(&registration)?;
        if &registration.work_item_id != work_item_id
            || reservation.repository_id != registration.repository_id
            || registration.generation <= reservation.generation
        {
            return Err(retirement_error(
                LogicalRetirementVerificationError::BindingMismatch,
            ));
        }
        let subject = LogicalRetirementSubject::select(
            &reservation,
            Some(registration.generation),
            pinned.binding_digest()?,
            logical_resource_id,
        )
        .map_err(retirement_error)?;
        pinned.require_current()?;
        Ok(subject)
    }
}

struct RetirementStore {
    path: PathBuf,
    common_path: PathBuf,
    common: PinnedRoot,
    store: PinnedRoot,
}

impl RetirementStore {
    fn open(store: &CoordinationStore) -> Result<Self, CoordinationError> {
        let common_path = store.common_dir.canonicalize().map_err(retirement_error)?;
        let common = PinnedRoot::open(&common_path).map_err(retirement_error)?;
        let path = common_path.join(".ai-cockpit/coordination/v1");
        let store = PinnedRoot::open(&path).map_err(retirement_error)?;
        Ok(Self {
            path,
            common_path,
            common,
            store,
        })
    }

    fn require_current(&self) -> Result<(), CoordinationError> {
        self.common.require_current().map_err(retirement_error)?;
        self.store.require_current().map_err(retirement_error)
    }

    fn binding_digest(&self) -> Result<Digest, CoordinationError> {
        self.require_current()?;
        let common = self.common.directory().map_err(retirement_error)?;
        let store = self.store.directory().map_err(retirement_error)?;
        cockpit_protocol::digest_json(&(
            "ai-cockpit:logical-retirement-store-binding:v1",
            directory_identity(&self.common_path, &common).map_err(retirement_error)?,
            directory_identity(&self.path, &store).map_err(retirement_error)?,
        ))
        .map_err(retirement_error)
    }

    fn lock_existing_store(&self) -> Result<std::fs::File, CoordinationError> {
        let base = self.store.directory().map_err(retirement_error)?;
        let path = self.path.join(".lock");
        let mut options = OpenOptions::new();
        options.read(true).write(true).follow(FollowSymlinks::No);
        let file = base
            .open_with(".lock", &options)
            .map_err(retirement_error)?;
        if !file.metadata().map_err(retirement_error)?.is_file() {
            return Err(retirement_error("coordination lock is not a regular file"));
        }
        let lock = lock_state_file_handle(file.into_std(), &path)?;
        self.require_current()?;
        Ok(lock)
    }
}

fn logical_marker_name(
    repository: &Digest,
    exact_logical_resource_id: &str,
) -> Result<String, CoordinationError> {
    let key = cockpit_protocol::digest_json(&(
        "ai-cockpit:logical-retirement-receipt-key:v1",
        repository,
        exact_logical_resource_id,
    ))
    .map_err(retirement_error)?;
    Ok(format!(
        "logical-retirement-{}.json",
        key.as_str().trim_start_matches("sha256:")
    ))
}

fn read_state_record<T: serde::de::DeserializeOwned>(
    base: &Dir,
    store_path: &Path,
    kind: &str,
    id: &str,
) -> Result<T, CoordinationError> {
    let path = store_path.join(kind);
    let directory =
        open_cap_directory_nofollow_strict(base, kind, &path).map_err(retirement_error)?;
    let name = format!("{id}.json");
    let bytes = read_cap_file_nofollow_bounded(
        &directory,
        &name,
        &path.join(&name),
        MAX_STATE_RECORD_BYTES,
    )
    .map_err(retirement_error)?;
    crate::reject_duplicate_json_keys(&bytes).map_err(retirement_error)?;
    serde_json::from_slice(&bytes).map_err(retirement_error)
}

fn unix_now() -> Result<i64, CoordinationError> {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(retirement_error)?
        .as_secs();
    i64::try_from(seconds).map_err(retirement_error)
}

fn retirement_error(error: impl std::fmt::Display) -> CoordinationError {
    CoordinationError::RecoveryRequired(error.to_string())
}
