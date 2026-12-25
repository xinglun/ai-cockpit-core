use crate::resource_lifecycle::cleanup_observation::CleanupObservationSubject;
use cap_std::fs::Dir;
use cockpit_core::Digest;
use cockpit_git::{RemoteBranchObservation, RemoteBranchUnknown};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Confirmation {
    ObservationInterrupted,
    NetworkOrAccessUnconfirmed,
    NotAdvertisedUnconfirmed,
    PresentAtBoundRevision,
    PresentAtDifferentRevision,
    BindingUnconfirmed,
}

impl Confirmation {
    pub(super) fn from_observation(observation: RemoteBranchObservation, expected: &str) -> Self {
        match observation {
            RemoteBranchObservation::Present { oid } if oid == expected => {
                Self::PresentAtBoundRevision
            }
            RemoteBranchObservation::Present { .. } => Self::PresentAtDifferentRevision,
            RemoteBranchObservation::NotAdvertised => Self::NotAdvertisedUnconfirmed,
            RemoteBranchObservation::Unknown(RemoteBranchUnknown::Transport) => {
                Self::NetworkOrAccessUnconfirmed
            }
            RemoteBranchObservation::Unknown(_) => Self::BindingUnconfirmed,
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Pending {
    pub(super) subject: CleanupObservationSubject,
    pub(super) attempted_at: String,
    pub(super) confirmation: Confirmation,
}

pub(super) struct PendingStore {
    root: PathBuf,
    directory: Dir,
}

impl PendingStore {
    pub(super) fn open_existing(common: &Path) -> Option<Self> {
        let common_dir = Dir::open_ambient_dir(common, cap_std::ambient_authority()).ok()?;
        let name = "cockpit-cleanup-observations";
        let root = common.join(name);
        let directory = crate::open_cap_directory_nofollow_strict(&common_dir, name, &root).ok()?;
        Some(Self { root, directory })
    }

    pub(super) fn open(common: &Path) -> Option<Self> {
        let common_dir = Dir::open_ambient_dir(common, cap_std::ambient_authority()).ok()?;
        let name = "cockpit-cleanup-observations";
        let root = common.join(name);
        let directory = crate::create_and_open_cap_directory(&common_dir, name, &root).ok()?;
        Some(Self { root, directory })
    }

    fn location(&self, work_item_id: &str) -> (String, PathBuf) {
        let key = Digest::sha256_bytes(work_item_id.as_bytes());
        let name = format!("{}.json", &key.as_str()[7..]);
        let path = self.root.join(&name);
        (name, path)
    }

    pub(super) fn read(&self, work_item_id: &str) -> Result<Option<Pending>, ()> {
        let (name, path) = self.location(work_item_id);
        let bytes = match crate::evidence_store::read_cap_file_nofollow_bounded(
            &self.directory,
            &name,
            &path,
            16 * 1024,
        ) {
            Ok(bytes) => bytes,
            Err(crate::ObserverError::Read { source, .. })
                if source.kind() == std::io::ErrorKind::NotFound =>
            {
                return Ok(None);
            }
            Err(_) => return Err(()),
        };
        let record: Pending = serde_json::from_slice(&bytes).map_err(|_| ())?;
        if record.subject.work_item_id != work_item_id
            || chrono::DateTime::parse_from_rfc3339(&record.attempted_at).is_err()
        {
            return Err(());
        }
        Ok(Some(record))
    }

    pub(super) fn rotate_discovery_lane(&self) -> Result<bool, ()> {
        let name = "next-discovery-lane";
        let path = self.root.join(name);
        let prefer_live = match crate::evidence_store::read_cap_file_nofollow_bounded(
            &self.directory,
            name,
            &path,
            1,
        ) {
            Ok(bytes) if bytes.as_slice() == b"1" => true,
            Ok(bytes) if bytes.as_slice() == b"0" => false,
            Err(crate::ObserverError::Read { source, .. })
                if source.kind() == std::io::ErrorKind::NotFound =>
            {
                true
            }
            _ => return Err(()),
        };
        let next = if prefer_live { b"0" } else { b"1" };
        crate::evidence_store::atomic_replace_cap_strict(&self.directory, name, &path, next)
            .map_err(|_| ())?;
        Ok(prefer_live)
    }

    pub(super) fn write(&self, record: &Pending) -> Result<(), ()> {
        let (name, path) = self.location(&record.subject.work_item_id);
        let bytes = serde_json::to_vec(record).map_err(|_| ())?;
        crate::evidence_store::atomic_replace_cap_strict(&self.directory, &name, &path, &bytes)
            .map_err(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleanup_recheck_pending_record_survives_an_independent_process() {
        let variable = "COCKPIT_TEST_PENDING_RESTART_DIR";
        let old = "WI-001-old";
        if let Some(path) = std::env::var_os(variable) {
            let store = PendingStore::open(Path::new(&path)).unwrap();
            let read = store.read(old).unwrap().unwrap();
            assert_eq!(read.confirmation, Confirmation::NetworkOrAccessUnconfirmed);
            assert_eq!(read.subject.full_ref, "refs/heads/fixture");
            assert!(!store.rotate_discovery_lane().unwrap());
            eprintln!("pending restart record verified");
            return;
        }
        let common = tempfile::tempdir().unwrap();
        let digest = Digest::sha256_bytes(b"fixture");
        {
            let store = PendingStore::open(common.path()).unwrap();
            store
                .write(&Pending {
                    subject: CleanupObservationSubject {
                        repository_id: digest.to_string(),
                        work_item_id: old.into(),
                        contract_digest: digest.clone(),
                        retained_digest: digest.clone(),
                        configured_remote_digest: digest,
                        full_ref: "refs/heads/fixture".into(),
                        expected_revision: "0123456789012345678901234567890123456789".into(),
                    },
                    attempted_at: "2026-01-01T00:00:00Z".into(),
                    confirmation: Confirmation::NetworkOrAccessUnconfirmed,
                })
                .unwrap();
            assert!(store.rotate_discovery_lane().unwrap());
        }
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "cleanup_recheck::pending::tests::cleanup_recheck_pending_record_survives_an_independent_process",
                "--nocapture",
            ])
            .env(variable, common.path())
            .output()
            .unwrap();
        assert!(child.status.success(), "{:?}", child.stderr);
        assert!(String::from_utf8_lossy(&child.stderr).contains("pending restart record verified"));
    }

    #[test]
    fn cleanup_recheck_pending_record_survives_store_reopen_without_claiming_deletion() {
        let common = tempfile::tempdir().unwrap();
        let old = "WI-001-old";
        let digest = Digest::sha256_bytes(b"fixture");
        let mut record = Pending {
            subject: CleanupObservationSubject {
                repository_id: digest.to_string(),
                work_item_id: old.into(),
                contract_digest: digest.clone(),
                retained_digest: digest.clone(),
                configured_remote_digest: digest,
                full_ref: "refs/heads/topic".into(),
                expected_revision: "0123456789012345678901234567890123456789".into(),
            },
            attempted_at: "2026-01-01T00:00:00Z".into(),
            confirmation: Confirmation::ObservationInterrupted,
        };
        PendingStore::open(common.path())
            .unwrap()
            .write(&record)
            .unwrap();
        let recovered = PendingStore::open_existing(common.path()).unwrap();
        let retained = recovered.read(old).unwrap().unwrap();
        assert_eq!(retained.subject, record.subject);
        assert_eq!(retained.confirmation, Confirmation::ObservationInterrupted);
        assert!(recovered.read("WI-002-other").unwrap().is_none());
        assert!(recovered.rotate_discovery_lane().unwrap());
        assert!(
            !PendingStore::open(common.path())
                .unwrap()
                .rotate_discovery_lane()
                .unwrap()
        );
        for (observed, expected) in [
            (
                RemoteBranchObservation::Unknown(RemoteBranchUnknown::Transport),
                Confirmation::NetworkOrAccessUnconfirmed,
            ),
            (
                RemoteBranchObservation::NotAdvertised,
                Confirmation::NotAdvertisedUnconfirmed,
            ),
            (
                RemoteBranchObservation::Present {
                    oid: record.subject.expected_revision.clone(),
                },
                Confirmation::PresentAtBoundRevision,
            ),
        ] {
            record.confirmation =
                Confirmation::from_observation(observed, &record.subject.expected_revision);
            recovered.write(&record).unwrap();
            let reopen = PendingStore::open(common.path()).unwrap();
            assert_eq!(reopen.read(old).unwrap().unwrap().confirmation, expected);
        }
    }
}
