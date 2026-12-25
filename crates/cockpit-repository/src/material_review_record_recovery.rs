use super::{
    Digest, Dir, ObserverError, Path,
    material_review_record_rule::{
        material_review_recovery_route, may_clear_terminal_intent, prior_intent_matches,
    },
    read_cap_file_nofollow_bounded,
};
use crate::lifecycle_lock_guard::LifecycleLockGuard;
use serde::{Deserialize, Serialize};
use std::{io::ErrorKind, path::PathBuf};

const SCHEMA_VERSION: u32 = 1;
const INTENT_BYTES: u64 = 4096;

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct MaterialReviewIntent {
    schema_version: u32,
    binding_digest: Digest,
    recorded_at: String,
    sidecar_digest: Digest,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    terminal_binding_digest: Option<Digest>,
}

pub(super) struct MaterialReviewJournal {
    directory: Dir,
    name: String,
    path: PathBuf,
    binding_digest: Digest,
    original: Option<(MaterialReviewIntent, Vec<u8>)>,
}

impl MaterialReviewJournal {
    pub(super) fn open(
        lock: &LifecycleLockGuard,
        work_item_id: &str,
        request_hex: &str,
        binding_digest: Digest,
        evidence: &Dir,
        evidence_name: &str,
        sidecar_path: &Path,
    ) -> Result<Self, ObserverError> {
        let sidecar_present = match evidence.symlink_metadata(evidence_name) {
            Ok(_) => true,
            Err(error) if error.kind() == ErrorKind::NotFound => false,
            Err(source) => {
                return Err(ObserverError::Read {
                    path: sidecar_path.into(),
                    source,
                });
            }
        };
        let Some((directory, path)) = lock.material_review_intents(!sidecar_present)? else {
            return Err(orphaned_sidecar(sidecar_path));
        };
        let name = format!("{work_item_id}.{request_hex}.material-review-intent.json");
        let path = path.join(&name);
        let original = match read_cap_file_nofollow_bounded(&directory, &name, &path, INTENT_BYTES)
        {
            Ok(bytes) => {
                crate::reject_duplicate_json_keys(&bytes).map_err(|message| {
                    ObserverError::State {
                        path: path.clone(),
                        message,
                    }
                })?;
                Some((
                    serde_json::from_slice::<MaterialReviewIntent>(&bytes).map_err(|error| {
                        ObserverError::State {
                            path: path.clone(),
                            message: format!("invalid private material-review intent: {error}"),
                        }
                    })?,
                    bytes,
                ))
            }
            Err(ObserverError::Read { source, .. }) if source.kind() == ErrorKind::NotFound => None,
            Err(error) => return Err(error),
        };
        let (begin, resume) = material_review_recovery_route!(
            original
                .as_ref()
                .map(|(intent, _)| (intent.schema_version, &intent.binding_digest)),
            SCHEMA_VERSION,
            &binding_digest,
            sidecar_present
        );
        if !begin && !resume {
            if original.is_none() {
                return Err(orphaned_sidecar(sidecar_path));
            }
            return Err(ObserverError::State {
                path,
                message: "material_review_intent_binding_changed: current request, authority or Summary does not match the private intent; evidence retained. Stop this request rather than repeating it.".into(),
            });
        }
        Ok(Self {
            directory,
            name,
            path,
            binding_digest,
            original,
        })
    }

    pub(super) fn recorded_at(&self) -> Option<&str> {
        self.original
            .as_ref()
            .map(|(intent, _)| intent.recorded_at.as_str())
    }

    pub(super) fn require_or_begin(
        &self,
        recorded_at: &str,
        expected_sidecar: &Digest,
        terminal_binding: &Digest,
    ) -> Result<Vec<u8>, ObserverError> {
        if let Some((original, bytes)) = &self.original {
            if original.sidecar_digest != *expected_sidecar
                || original
                    .terminal_binding_digest
                    .as_ref()
                    .is_some_and(|expected| expected != terminal_binding)
            {
                return Err(ObserverError::State {
                    path: self.path.clone(),
                    message: "private material-review intent does not bind the regenerated sidecar"
                        .into(),
                });
            }
            return Ok(bytes.clone());
        }
        let intent = MaterialReviewIntent {
            schema_version: SCHEMA_VERSION,
            binding_digest: self.binding_digest.clone(),
            recorded_at: recorded_at.into(),
            sidecar_digest: expected_sidecar.clone(),
            terminal_binding_digest: Some(terminal_binding.clone()),
        };
        let bytes = serde_json::to_vec(&intent).map_err(|error| ObserverError::State {
            path: self.path.clone(),
            message: error.to_string(),
        })?;
        crate::evidence_store::write_cap_immutable(
            &self.directory,
            &self.name,
            &self.path,
            &bytes,
        )?;
        Ok(bytes)
    }

    pub(super) fn cleanup_if_exact_terminal(
        root: &Path,
        lock: &LifecycleLockGuard,
        work_item_id: &str,
        request_hex: &str,
        prior_intent: Option<&[u8]>,
        observe_terminal_binding: impl FnOnce(&str, &Digest) -> Result<Option<Digest>, ObserverError>,
    ) -> Result<(), ObserverError> {
        let Some((directory, base)) = lock.material_review_intents(false)? else {
            return Ok(());
        };
        let name = format!("{work_item_id}.{request_hex}.material-review-intent.json");
        let path = base.join(&name);
        let bytes = match read_cap_file_nofollow_bounded(&directory, &name, &path, INTENT_BYTES) {
            Ok(bytes) => bytes,
            Err(ObserverError::Read { source, .. }) if source.kind() == ErrorKind::NotFound => {
                return Ok(());
            }
            Err(error) => return Err(error),
        };
        if !prior_intent_matches!(
            prior_intent,
            bytes.as_slice(),
            |left: &[u8], right: &[u8]| left == right
        ) {
            return Ok(());
        }
        crate::reject_duplicate_json_keys(&bytes).map_err(|message| ObserverError::State {
            path: path.clone(),
            message,
        })?;
        let intent: MaterialReviewIntent =
            serde_json::from_slice(&bytes).map_err(|error| ObserverError::State {
                path: path.clone(),
                message: format!("invalid private material-review intent: {error}"),
            })?;
        let Some(expected) = intent.terminal_binding_digest else {
            return Ok(());
        };
        if intent.schema_version != SCHEMA_VERSION {
            return Ok(());
        }
        let observed = observe_terminal_binding(&intent.recorded_at, &intent.sidecar_digest)?;
        lock.require_subject(root, work_item_id)?;
        if may_clear_terminal_intent!(
            observed.as_ref(),
            &expected,
            read_cap_file_nofollow_bounded(&directory, &name, &path, INTENT_BYTES)?,
            bytes,
            |left: Vec<u8>, right: Vec<u8>| left == right
        ) {
            directory
                .remove_file(&name)
                .map_err(|source| ObserverError::Read {
                    path: path.clone(),
                    source,
                })?;
            crate::evidence_store::sync_cap_directory(&directory, &path)?;
        }
        Ok(())
    }
}

fn orphaned_sidecar(path: &Path) -> ObserverError {
    ObserverError::State {
        path: path.into(),
        message: "material_review_orphaned_sidecar: no private intent binds this receipt; evidence retained. Stop this request rather than repeating it.".into(),
    }
}
