use crate::{
    CoordinationError, CoordinationStore,
    collaboration::composition_scope_rule::{
        can_project_deferred_scope_conflict, may_prepare_deferred_scope_successor,
        may_reconcile_composition_scope, may_retire_deferred_scope_predecessor,
        scope_custody_needs_review, scopes_require_isolation,
    },
    composition_egress::CompositionCustodyHandoff,
    evidence_store::{
        create_and_open_cap_directory, open_cap_existing_nofollow,
        open_optional_cap_directory_nofollow, open_or_create_cap_nofollow,
        read_cap_file_nofollow_bounded, sync_cap_directory, write_cap_immutable,
    },
    resource_claim_rule::resource_claims_conflict,
};
use cap_std::fs::Dir;
use cockpit_core::Digest;
use cockpit_protocol::{CompositionBinding, ResourceClaim, ResourceClaimMode};
use cockpit_verification::composition::CompositionSupervisorReceipt;
use serde::{Deserialize, Serialize};
use std::{
    fs::File,
    io,
    path::{Path, PathBuf},
};

const MAX_SCOPE_BYTES: u64 = 256 * 1024;
const CLAIM_SUFFIX: &str = ".scope.json";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct CompositionScopeClaim {
    schema_version: u32,
    pub(crate) attempt_id: String,
    pub(crate) run_nonce: String,
    pub(crate) owner_work_item_id: String,
    owner_worktree: String,
    pub(crate) generation: u64,
    pub(crate) binding: CompositionBinding,
    resources: Vec<ResourceClaim>,
}

impl CompositionScopeClaim {
    pub(crate) fn matches_receipt(&self, receipt: &CompositionSupervisorReceipt) -> bool {
        receipt.attempt_id == self.attempt_id
            && receipt.run_nonce == self.run_nonce
            && receipt.generation == self.generation
            && receipt.repository_id == self.binding.repository_id
            && receipt.target_sha == self.binding.target_sha
            && receipt.runtime_digest == self.binding.verifier.runtime_digest
            && receipt.runtime_version == self.binding.verifier.runtime_version
    }

    fn footprint(
        store: &CoordinationStore,
        owner_work_item_id: &str,
        generation: u64,
        attempt_id: String,
        run_nonce: String,
        binding: CompositionBinding,
    ) -> Result<Self, CoordinationError> {
        if !binding
            .participant_work_items
            .iter()
            .any(|id| id == owner_work_item_id)
            || binding.participant_work_items.len() != binding.participant_heads.len()
            || binding.participant_heads.len() != binding.contract_digests.len()
        {
            return Err(state("the exact composition scope cannot be observed"));
        }
        let mut resources = Vec::new();
        let mut owner_worktree = None;
        for (index, id) in binding.participant_work_items.iter().enumerate() {
            let registered = store.read_composition_scope_registration(id)?;
            if registered.work_item_id != *id
                || registered.repository_id != binding.repository_id
                || registered.head != binding.participant_heads[index]
                || registered.contract_digest != binding.contract_digests[index]
                || (id == owner_work_item_id && registered.generation != generation)
            {
                return Err(state(&format!(
                    "composition scope drifted at participant {id}"
                )));
            }
            resources.extend(registered.declaration.resource_claims.iter().cloned());
            if id == owner_work_item_id {
                owner_worktree = Some(registered.worktree_path);
            }
        }
        Ok(Self {
            schema_version: 1,
            attempt_id,
            run_nonce,
            owner_work_item_id: owner_work_item_id.to_owned(),
            owner_worktree: owner_worktree
                .ok_or_else(|| state("missing composition owner worktree"))?,
            generation,
            binding,
            resources,
        })
    }

    fn conflict(&self, other: &Self) -> Option<String> {
        let participant = self
            .binding
            .participant_work_items
            .iter()
            .find(|id| other.binding.participant_work_items.contains(id));
        let resource = self.resources.iter().find(|requested| {
            other.resources.iter().any(|occupied| {
                resource_claims_conflict!(
                    requested.resource_id == occupied.resource_id,
                    requested.mode == ResourceClaimMode::Exclusive,
                    occupied.mode == ResourceClaimMode::Exclusive,
                    requested.serial,
                    occupied.serial
                )
            })
        });
        if !scopes_require_isolation!(participant.is_some(), resource.is_some()) {
            return None;
        }
        participant.map_or_else(
            || resource.map(|claim| format!("resource {}", claim.resource_id)),
            |id| Some(format!("participant {id}")),
        )
    }
}

struct ScopeStorage {
    active: Dir,
    locks: Dir,
    display: PathBuf,
}

impl ScopeStorage {
    fn open(store: &CoordinationStore) -> Result<Self, CoordinationError> {
        let root_path = store.root();
        let root = Dir::open_ambient_dir(root_path, cap_std::ambient_authority())
            .map_err(|error| io_error(root_path, error))?;
        let display = root_path.join("composition-scopes");
        let scopes = create_and_open_cap_directory(&root, "composition-scopes", &display)
            .map_err(observation_error)?;
        let active_path = display.join("active");
        let active = create_and_open_cap_directory(&scopes, "active", &active_path)
            .map_err(observation_error)?;
        let locks = create_and_open_cap_directory(&scopes, "locks", &display.join("locks"))
            .map_err(observation_error)?;
        sync_cap_directory(&scopes, &display).map_err(observation_error)?;
        sync_cap_directory(&root, root_path).map_err(observation_error)?;
        Ok(Self {
            active,
            locks,
            display: active_path,
        })
    }

    fn open_existing(
        store: &CoordinationStore,
        claim_name: &str,
    ) -> Result<Option<Self>, CoordinationError> {
        let root_path = store.root();
        let root = Dir::open_ambient_dir(root_path, cap_std::ambient_authority())
            .map_err(|error| io_error(root_path, error))?;
        let display = root_path.join("composition-scopes");
        let Some(scopes) =
            open_optional_cap_directory_nofollow(&root, "composition-scopes", &display)
                .map_err(observation_error)?
        else {
            return Ok(None);
        };
        let active_path = display.join("active");
        let Some(active) = open_optional_cap_directory_nofollow(&scopes, "active", &active_path)
            .map_err(observation_error)?
        else {
            return Ok(None);
        };
        match active.symlink_metadata(claim_name) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(io_error(&active_path.join(claim_name), error)),
            Ok(_) => {}
        }
        let Some(locks) =
            open_optional_cap_directory_nofollow(&scopes, "locks", &display.join("locks"))
                .map_err(observation_error)?
        else {
            return Err(state("composition scope lock directory is unavailable"));
        };
        Ok(Some(Self {
            active,
            locks,
            display: active_path,
        }))
    }

    fn existing_owner_lock_is_available(&self, attempt: &str) -> Result<bool, CoordinationError> {
        let name = format!("{}.lock", key(attempt));
        let display = self.display.with_file_name("locks").join(&name);
        let file =
            open_cap_existing_nofollow(&self.locks, &name, &display).map_err(observation_error)?;
        match file.try_lock_shared() {
            Ok(()) => Ok(true),
            Err(std::fs::TryLockError::WouldBlock) => Ok(false),
            Err(std::fs::TryLockError::Error(source)) => Err(io_error(&display, source)),
        }
    }

    fn attempt_lock(&self, attempt: &str) -> Result<Option<ScopeAttemptLock>, CoordinationError> {
        let name = format!("{}.lock", key(attempt));
        let file = open_or_create_cap_nofollow(&self.locks, &name, &self.display.join(&name))
            .map_err(observation_error)?;
        match file.try_lock() {
            Ok(()) => Ok(Some(ScopeAttemptLock(file))),
            Err(std::fs::TryLockError::WouldBlock) => Ok(None),
            Err(std::fs::TryLockError::Error(source)) => {
                Err(io_error(&self.display.join(&name), source))
            }
        }
    }

    fn claims(&self) -> Result<Vec<CompositionScopeClaim>, CoordinationError> {
        let mut claims = Vec::new();
        let entries = self
            .active
            .entries()
            .map_err(|error| io_error(&self.display, error))?;
        for entry in entries {
            let name = entry
                .map_err(|error| io_error(&self.display, error))?
                .file_name();
            let Some(name) = name.to_str().filter(|name| name.ends_with(CLAIM_SUFFIX)) else {
                continue;
            };
            let bytes = self.read(name)?;
            let claim: CompositionScopeClaim =
                serde_json::from_slice(&bytes).map_err(|error| state(&error.to_string()))?;
            if claim.schema_version != 1 || claim_name(&claim.attempt_id) != name {
                return Err(state(
                    "composition scope record has an invalid attempt identity",
                ));
            }
            claims.push(claim);
        }
        claims.sort_by(|left, right| left.attempt_id.cmp(&right.attempt_id));
        Ok(claims)
    }

    fn read(&self, name: &str) -> Result<Vec<u8>, CoordinationError> {
        read_cap_file_nofollow_bounded(
            &self.active,
            name,
            &self.display.join(name),
            MAX_SCOPE_BYTES,
        )
        .map_err(observation_error)
    }

    fn write(&self, name: &str, bytes: &[u8]) -> Result<(), CoordinationError> {
        write_cap_immutable(&self.active, name, &self.display.join(name), bytes)
            .map_err(observation_error)?;
        Ok(())
    }

    fn may_have_released(&self, claim: &CompositionScopeClaim) -> Result<bool, CoordinationError> {
        let name = armed_name(&claim.attempt_id);
        match self.active.symlink_metadata(&name) {
            Ok(_) => {
                let expected = Digest::sha256_bytes(&encode(claim)?);
                if self.read(&name)? != expected.as_str().as_bytes() {
                    return Err(state("composition release marker does not match its scope"));
                }
                Ok(true)
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(io_error(&self.display.join(name), error)),
        }
    }

    fn remove(&self, claim: &CompositionScopeClaim) -> Result<(), CoordinationError> {
        let name = claim_name(&claim.attempt_id);
        if self.read(&name)? != encode(claim)? {
            return Err(state("exact composition scope changed; do not release it"));
        }
        self.active
            .remove_file(&name)
            .map_err(|error| io_error(&self.display.join(name), error))?;
        sync_cap_directory(&self.active, &self.display).map_err(observation_error)?;
        let armed = armed_name(&claim.attempt_id);
        match self.active.remove_file(&armed) {
            Ok(()) => sync_cap_directory(&self.active, &self.display).map_err(observation_error),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(io_error(&self.display.join(armed), error)),
        }
    }
}

struct OwnedScopeObservation {
    storage: ScopeStorage,
    name: String,
    original: Vec<u8>,
    claim: CompositionScopeClaim,
}

fn observe_owned_scope_claim(
    store: &CoordinationStore,
    owner: &str,
    attempt: &str,
) -> Result<Option<OwnedScopeObservation>, CoordinationError> {
    let name = claim_name(attempt);
    let Some(storage) = ScopeStorage::open_existing(store, &name)? else {
        return Ok(None);
    };
    let original = storage.read(&name)?;
    let claim: CompositionScopeClaim =
        serde_json::from_slice(&original).map_err(|error| state(&error.to_string()))?;
    if claim.schema_version != 1 || claim.attempt_id != attempt {
        return Err(state(
            "owning Outcome does not match the exact custody attempt",
        ));
    }
    if claim.owner_work_item_id != owner {
        return Ok(None);
    }
    Ok(Some(OwnedScopeObservation {
        storage,
        name,
        original,
        claim,
    }))
}

pub(crate) fn observe_deferred_scope_conflict(
    store: &CoordinationStore,
    owner: &str,
    generation: u64,
    binding: &CompositionBinding,
    refusal: cockpit_verification::composition::DeferredRetryRefusal,
    receipt: &CompositionSupervisorReceipt,
) -> Result<Option<CoordinationError>, CoordinationError> {
    let Some(OwnedScopeObservation {
        storage,
        name,
        original,
        claim,
    }) = observe_owned_scope_claim(store, owner, &receipt.attempt_id)?
    else {
        return Ok(None);
    };
    let current = CompositionScopeClaim::footprint(
        store,
        owner,
        generation,
        receipt.attempt_id.clone(),
        receipt.run_nonce.clone(),
        binding.clone(),
    )?;
    let exact = claim == current && claim.matches_receipt(receipt);
    if !exact {
        return Ok(None);
    }
    let parent_absent = storage.existing_owner_lock_is_available(&claim.attempt_id)?;
    let armed = storage.may_have_released(&claim)?;
    if !can_project_deferred_scope_conflict!(exact, armed, storage.read(&name)? == original) {
        return Ok(None);
    }
    Ok(Some(CoordinationError::CompositionScopeConflict {
        subject: format!("participant {owner}"),
        owning_work_item_id: claim.owner_work_item_id,
        owning_attempt_id: claim.attempt_id,
        owning_worktree: claim.owner_worktree,
        deferred_retry_refusal: Some(refusal),
        human_action_required: scope_custody_needs_review!(parent_absent, armed, false),
    }))
}

pub(crate) fn observe_custody_handoff(
    store: &CoordinationStore,
    owner: &str,
    attempt: &str,
    exact_stop_proof: impl FnOnce(&CompositionScopeClaim) -> bool,
) -> Result<Option<CompositionCustodyHandoff>, CoordinationError> {
    let Some(OwnedScopeObservation {
        storage,
        name,
        original,
        claim,
    }) = observe_owned_scope_claim(store, owner, attempt)?
    else {
        return Ok(None);
    };
    let parent_absent = storage.existing_owner_lock_is_available(attempt)?;
    let armed = storage.may_have_released(&claim)?;
    if storage.read(&name)? != original {
        return Err(state(
            "composition custody changed while reading the owning Outcome",
        ));
    }
    let exact_stop = parent_absent && armed && exact_stop_proof(&claim);
    if may_reconcile_composition_scope!(parent_absent, armed, exact_stop) {
        return Ok(None);
    }
    Ok(Some(CompositionCustodyHandoff::new(
        owner,
        attempt,
        scope_custody_needs_review!(parent_absent, armed, exact_stop),
    )))
}

struct ScopeAttemptLock(File);

impl Drop for ScopeAttemptLock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

pub(crate) struct CompositionScopeLease<'a> {
    store: &'a CoordinationStore,
    storage: ScopeStorage,
    claim: CompositionScopeClaim,
    _attempt_lock: ScopeAttemptLock,
    _compatibility_lock: File,
    deferred_predecessor: Option<(CompositionScopeClaim, ScopeAttemptLock)>,
}

impl<'a> CompositionScopeLease<'a> {
    pub(crate) fn begin(
        store: &'a CoordinationStore,
        owner: &str,
        generation: u64,
        attempt_id: String,
        run_nonce: String,
        binding: CompositionBinding,
        exact_stop_proof: impl Fn(&CompositionScopeClaim) -> bool,
    ) -> Result<Self, CoordinationError> {
        Self::begin_with_deferred_predecessor(
            store,
            owner,
            generation,
            attempt_id,
            run_nonce,
            binding,
            (exact_stop_proof, None),
        )
    }

    pub(crate) fn begin_with_deferred_predecessor(
        store: &'a CoordinationStore,
        owner: &str,
        generation: u64,
        attempt_id: String,
        run_nonce: String,
        binding: CompositionBinding,
        proofs: (
            impl Fn(&CompositionScopeClaim) -> bool,
            Option<&CompositionSupervisorReceipt>,
        ),
    ) -> Result<Self, CoordinationError> {
        let (exact_stop_proof, deferred_successor) = proofs;
        let compatibility = store.try_begin_composition_compatibility()?;
        store.with_lock(|| {
            let storage = ScopeStorage::open(store)?;
            let claim = CompositionScopeClaim::footprint(
                store, owner, generation, attempt_id, run_nonce, binding,
            )?;
            let mut deferred_predecessor = None;
            for occupied in storage.claims()? {
                let Some(conflict) = claim.conflict(&occupied) else {
                    continue;
                };
                let attempt_lock = storage.attempt_lock(&occupied.attempt_id)?;
                let armed = storage.may_have_released(&occupied)?;
                let parent_absent = attempt_lock.is_some();
                let exact_predecessor = deferred_successor
                    .is_some_and(|receipt| occupied.matches_receipt(receipt))
                    && occupied.owner_work_item_id == owner
                    && occupied.binding == claim.binding
                    && deferred_predecessor.is_none();
                if may_prepare_deferred_scope_successor!(parent_absent, armed, exact_predecessor)
                    && let Some(lock) = attempt_lock
                {
                    deferred_predecessor = Some((occupied, lock));
                    continue;
                }
                let exact_stop = parent_absent && armed && exact_stop_proof(&occupied);
                if may_reconcile_composition_scope!(parent_absent, armed, exact_stop) {
                    storage.remove(&occupied)?;
                } else {
                    return Err(CoordinationError::CompositionScopeConflict {
                        subject: conflict,
                        owning_work_item_id: occupied.owner_work_item_id,
                        owning_attempt_id: occupied.attempt_id,
                        owning_worktree: occupied.owner_worktree,
                        deferred_retry_refusal: None,
                        human_action_required: scope_custody_needs_review!(
                            parent_absent,
                            armed,
                            exact_stop
                        ),
                    });
                }
            }
            let attempt_lock = storage
                .attempt_lock(&claim.attempt_id)?
                .ok_or_else(|| state("the exact composition attempt already has an owner"))?;
            storage.write(&claim_name(&claim.attempt_id), &encode(&claim)?)?;
            Ok(Self {
                store,
                storage,
                claim,
                _attempt_lock: attempt_lock,
                _compatibility_lock: compatibility,
                deferred_predecessor,
            })
        })
    }

    pub(crate) fn arm(
        &self,
        receipt: &CompositionSupervisorReceipt,
    ) -> Result<(), CoordinationError> {
        if !self.claim.matches_receipt(receipt) {
            return Err(state(
                "composition release receipt does not match its exact scope",
            ));
        }
        self.store.with_lock(|| {
            let current = CompositionScopeClaim::footprint(
                self.store,
                &self.claim.owner_work_item_id,
                self.claim.generation,
                self.claim.attempt_id.clone(),
                self.claim.run_nonce.clone(),
                self.claim.binding.clone(),
            )?;
            let body = encode(&self.claim)?;
            if current != self.claim
                || self.storage.read(&claim_name(&self.claim.attempt_id))? != body
            {
                return Err(state(
                    "composition participant or resource scope changed before release",
                ));
            }
            let digest = Digest::sha256_bytes(&body);
            self.storage.write(
                &armed_name(&self.claim.attempt_id),
                digest.as_str().as_bytes(),
            )
        })
    }

    pub(crate) fn finish(self) -> Result<(), CoordinationError> {
        self.finish_successor(false)
    }

    pub(crate) fn finish_successor(
        self,
        retire_predecessor: bool,
    ) -> Result<(), CoordinationError> {
        self.store.with_lock(|| {
            if may_retire_deferred_scope_predecessor!(
                self.deferred_predecessor.is_some(),
                retire_predecessor
            ) && let Some((predecessor, _lock)) = &self.deferred_predecessor
            {
                self.storage.remove(predecessor)?;
            }
            self.storage.remove(&self.claim)
        })
    }
}

fn key(attempt_id: &str) -> String {
    Digest::sha256_bytes(attempt_id.as_bytes()).as_str()[7..].to_owned()
}

fn claim_name(attempt: &str) -> String {
    format!("{}{}", key(attempt), CLAIM_SUFFIX)
}

fn armed_name(attempt: &str) -> String {
    format!("{}.release", key(attempt))
}

fn encode(claim: &CompositionScopeClaim) -> Result<Vec<u8>, CoordinationError> {
    let bytes = serde_json::to_vec(claim).map_err(|error| state(&error.to_string()))?;
    if bytes.len() as u64 > MAX_SCOPE_BYTES {
        return Err(state("composition scope exceeds the bounded receipt size"));
    }
    Ok(bytes)
}

fn state(reason: &str) -> CoordinationError {
    CoordinationError::RecoveryRequired(reason.to_owned())
}

fn observation_error(error: crate::ObserverError) -> CoordinationError {
    state(&error.to_string())
}

fn io_error(path: &Path, source: io::Error) -> CoordinationError {
    CoordinationError::Io {
        path: path.to_path_buf(),
        source,
    }
}

#[cfg(test)]
mod tests;
