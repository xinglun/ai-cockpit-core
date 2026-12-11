pub(super) mod archive_transaction;
mod authority_termination_startup_rule;
pub(super) use authority_termination_startup_rule::WriterPurpose;
use authority_termination_startup_rule::{
    retain_pending_during_authority_termination, retain_pending_during_parallel_coordination,
};
mod batch_ledger_publication_rule;
mod verification_generation;
mod writer_admission_rule;
#[cfg(test)]
mod writer_admission_tests;
use super::*;
use batch_ledger_publication_rule::{
    PublicationStartup, ReadMode, public_outcome_read_mode, publication_read_can_recover,
    publication_read_must_try_lock, publication_startup_route,
};
use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};
use writer_admission_rule::{WriterAttempt, WriterWaitRoute, writer_wait_route};
pub(super) mod ordinary_finish;
pub(super) use verification_generation::OriginalVerificationRecording;
use verification_generation::RecordStore;

std::thread_local! {
    static HELD_SUBJECTS: RefCell<Vec<Weak<LockedSubject>>> = const { RefCell::new(Vec::new()) };
}
pub(crate) struct LifecycleLockGuard(Rc<LockedSubject>);

#[derive(Clone, Copy)]
pub(super) enum VerificationFile {
    Summary,
    Evidence,
}

const PRIVATE_RECORDS: &str = ".cockpit-transactions";
const TRANSACTION_IGNORE_BYTES: &[u8] = b"*\n";
const FENCE_IGNORE_BYTES: &[u8] = b"/.gitignore\n/*.verification-pending\n";

pub(super) fn is_regenerable_initialization_file(root: &Path, relative: &str) -> bool {
    let expected = match relative {
        ".ai/evidence/.cockpit-transactions/.gitignore"
        | ".ai/locks/.cockpit-transactions/.gitignore"
        | ".ai/work-items/active/.cockpit-transactions/.gitignore" => TRANSACTION_IGNORE_BYTES,
        ".ai/locks/.gitignore" | ".ai/locks/.cockpit-transactions/fence-ignore" => {
            FENCE_IGNORE_BYTES
        }
        _ => return false,
    };
    let check = (|| -> Result<bool, ObserverError> {
        let pinned = legacy_closeout_source::PinnedRoot::open(root)?;
        let mut directory = pinned.directory()?;
        let mut display = root.to_path_buf();
        let mut parts = relative.split('/').peekable();
        while let Some(name) = parts.next() {
            display.push(name);
            if parts.peek().is_some() {
                directory = open_cap_directory_nofollow_strict(&directory, name, &display)?;
            } else {
                let bytes = legacy_closeout_source::read_regular_cap_bounded(
                    &directory,
                    name,
                    &display,
                    expected.len() as u64,
                )?;
                pinned.require_current()?;
                return Ok(bytes == expected);
            }
        }
        Ok(false)
    })();
    matches!(check, Ok(true))
}

#[cfg(not(windows))]
fn open_private_stage(holding: &Dir, name: &str, stage: &Path) -> Result<Dir, ObserverError> {
    open_cap_directory_nofollow_strict(holding, name, stage)
}

#[cfg(windows)]
fn open_private_stage(holding: &Dir, name: &str, stage: &Path) -> Result<Dir, ObserverError> {
    use cap_fs_ext::OpenOptionsMaybeDirExt;
    use cap_std::fs::OpenOptionsExt;
    use std::os::windows::fs::MetadataExt;
    use windows_sys::Win32::{
        Foundation::GENERIC_READ,
        Storage::FileSystem::{
            DELETE, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_SHARE_READ,
            FILE_SHARE_WRITE,
        },
    };

    let io = |source| ObserverError::Read {
        path: stage.into(),
        source,
    };
    let mut options = CapOpenOptions::new();
    options
        .read(true)
        .follow(FollowSymlinks::No)
        .maybe_dir(true)
        .access_mode(GENERIC_READ | DELETE)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS);
    let file = holding.open_with(name, &options).map_err(io)?.into_std();
    let metadata = file.metadata().map_err(io)?;
    if !metadata.is_dir() || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(ObserverError::State {
            path: stage.into(),
            message: "invalid lifecycle transaction staging directory".into(),
        });
    }
    Ok(Dir::from_std_file(file))
}

#[cfg(not(windows))]
fn install_private_stage(
    holding: &Dir,
    name: &str,
    _staged: &Dir,
    parent: &Dir,
) -> std::io::Result<()> {
    holding.rename(name, parent, PRIVATE_RECORDS)
}

#[cfg(windows)]
fn install_private_stage(
    _holding: &Dir,
    _name: &str,
    staged: &Dir,
    parent: &Dir,
) -> std::io::Result<()> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::{
        Wdk::Storage::FileSystem::{
            FILE_RENAME_INFORMATION, FileRenameInformation, NtSetInformationFile,
        },
        Win32::{Foundation::RtlNtStatusToDosError, System::IO::IO_STATUS_BLOCK},
    };

    let leaf = PRIVATE_RECORDS.encode_utf16().collect::<Vec<_>>();
    let bytes = size_of::<FILE_RENAME_INFORMATION>() + leaf.len() * size_of::<u16>();
    let mut buffer = vec![0_usize; bytes.div_ceil(size_of::<usize>())];
    let info = buffer.as_mut_ptr().cast::<FILE_RENAME_INFORMATION>();
    let mut io_status = IO_STATUS_BLOCK::default();
    let status = unsafe {
        (*info).Anonymous.ReplaceIfExists = false;
        (*info).RootDirectory = parent.as_raw_handle().cast();
        (*info).FileNameLength = (leaf.len() * size_of::<u16>()) as u32;
        std::ptr::copy_nonoverlapping(leaf.as_ptr(), (*info).FileName.as_mut_ptr(), leaf.len());
        NtSetInformationFile(
            staged.as_raw_handle().cast(),
            &mut io_status,
            info.cast(),
            bytes as u32,
            FileRenameInformation,
        )
    };
    if status == 0 {
        Ok(())
    } else {
        Err(std::io::Error::from_raw_os_error(
            unsafe { RtlNtStatusToDosError(status) } as i32,
        ))
    }
}

fn private_records(
    root: &Path,
    parent: &Dir,
    owner: &Path,
) -> Result<(Dir, PathBuf), ObserverError> {
    let path = owner.join(PRIVATE_RECORDS);
    let io = |source| ObserverError::Read {
        path: path.clone(),
        source,
    };
    let invalid = || ObserverError::State {
        path: path.clone(),
        message: "invalid lifecycle transaction directory".into(),
    };
    let owner_device = legacy_closeout_source::directory_identity(owner, parent)?[0];
    if matches!(parent.symlink_metadata(PRIVATE_RECORDS), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
    {
        let temporary = std::env::temp_dir().canonicalize().ok();
        let admin = root.join(".git");
        let mut holding = None;
        for base in std::iter::once(admin.as_path()).chain(temporary.as_deref()) {
            if base != admin && base.starts_with(root) {
                continue;
            }
            if let Ok(pinned) = legacy_closeout_source::PinnedRoot::open(base) {
                let dir = pinned.directory()?;
                if legacy_closeout_source::directory_identity(base, &dir)?[0] == owner_device {
                    holding = Some((base, pinned, dir));
                    break;
                }
            }
        }
        let (base, pinned, holding) = holding.ok_or_else(invalid)?;
        let name = loop {
            let sequence = NEXT_ATOMIC_WRITE_ID.fetch_add(1, Ordering::Relaxed);
            let name = format!("cockpit-private-init-{}-{sequence}", std::process::id());
            match holding.create_dir(&name) {
                Ok(()) => break name,
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(io(e)),
            }
        };
        let stage = base.join(&name);
        let staged = open_private_stage(&holding, &name, &stage)?;
        let install = (|| {
            evidence_store::write_cap_immutable(
                &staged,
                ".gitignore",
                &stage.join(".gitignore"),
                TRANSACTION_IGNORE_BYTES,
            )?;
            pinned.require_current()?;
            match install_private_stage(&holding, &name, &staged, parent) {
                Ok(()) => Ok(true),
                Err(e)
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::AlreadyExists | std::io::ErrorKind::DirectoryNotEmpty
                    ) =>
                {
                    Ok(false)
                }
                Err(e) => Err(io(e)),
            }
        })();
        let installed = matches!(install, Ok(true));
        if !installed {
            let _ = staged.remove_file(".gitignore");
        }
        drop(staged);
        if !installed {
            let _ = holding.remove_dir(&name);
        }
        install?;
    }
    let dir = open_cap_directory_nofollow_strict(parent, PRIVATE_RECORDS, &path)?;
    if legacy_closeout_source::directory_identity(&path, &dir)?[0] != owner_device
        || legacy_closeout_source::read_regular_cap_bounded(
            &dir,
            ".gitignore",
            &path.join(".gitignore"),
            2,
        )? != TRANSACTION_IGNORE_BYTES
    {
        return Err(invalid());
    }
    Ok((dir, path))
}

#[test]
fn private_transaction_directory_installs_and_reopens_without_replacing_records() {
    let checkout = tempfile::tempdir().unwrap();
    let root = checkout.path().canonicalize().unwrap();
    fs::create_dir(root.join(".git")).unwrap();
    let owner = root.join("active");
    fs::create_dir(&owner).unwrap();
    let pinned = legacy_closeout_source::PinnedRoot::open(&owner).unwrap();
    let parent = pinned.directory().unwrap();

    let (installed, path) = private_records(&root, &parent, &owner).unwrap();
    let identity = legacy_closeout_source::directory_identity(&path, &installed).unwrap();
    assert_eq!(
        installed.read(".gitignore").unwrap(),
        TRANSACTION_IGNORE_BYTES
    );
    installed.write("receipt", b"first").unwrap();
    let (reopened, same_path) = private_records(&root, &parent, &owner).unwrap();
    assert_eq!(path, same_path);
    assert_eq!(
        legacy_closeout_source::directory_identity(&same_path, &reopened).unwrap(),
        identity
    );
    let admin = legacy_closeout_source::PinnedRoot::open(&root.join(".git")).unwrap();
    let holding = admin.directory().unwrap();
    let contender = "different-stage";
    holding.create_dir(contender).unwrap();
    let staged =
        open_private_stage(&holding, contender, &root.join(".git").join(contender)).unwrap();
    staged.write("receipt", b"second").unwrap();
    assert!(install_private_stage(&holding, contender, &staged, &parent).is_err());
    assert_eq!(reopened.read("receipt").unwrap(), b"first");
}

fn protect_compatibility_fence(subject: &LockedSubject) -> Result<(), ObserverError> {
    let boundary = &subject.verification;
    let locks_path = subject.root.join(".ai/locks");
    let io = |source| ObserverError::Read {
        path: locks_path.join(".gitignore"),
        source,
    };
    match boundary.directory.symlink_metadata(".gitignore") {
        Ok(_) => return Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(io(error)),
    }
    let (private, path) = private_records(&subject.root, &boundary.directory, &locks_path)?;
    let rule = "fence-ignore";
    evidence_store::write_cap_immutable(&private, rule, &path.join(rule), FENCE_IGNORE_BYTES)?;
    subject.require_subject(&subject.root, &subject.work_item_id)?;
    match private.hard_link(rule, &boundary.directory, ".gitignore") {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        Err(error) => Err(io(error)),
    }
}

impl LifecycleLockGuard {
    pub(crate) fn require_subject(
        &self,
        root: &Path,
        work_item_id: &str,
    ) -> Result<(), ObserverError> {
        self.0.require_subject(root, work_item_id)
    }

    pub(crate) fn require_cleanup_observation_ready(
        &self,
        root: &Path,
        work_item_id: &str,
    ) -> Result<(), ObserverError> {
        self.require_subject(root, work_item_id)?;
        self.0.verification.require_committed()
    }

    pub(super) fn material_review_intents(
        &self,
        create: bool,
    ) -> Result<Option<(Dir, PathBuf)>, ObserverError> {
        self.private_publication_intents(create)
    }

    pub(super) fn private_publication_intents(
        &self,
        create: bool,
    ) -> Result<Option<(Dir, PathBuf)>, ObserverError> {
        let subject = &self.0;
        subject.require_subject(&subject.root, &subject.work_item_id)?;
        let directory = &subject.verification.directory;
        let owner = subject.root.join(".ai/locks");
        if !create
            && matches!(directory.symlink_metadata(PRIVATE_RECORDS), Err(error)
                if error.kind() == std::io::ErrorKind::NotFound)
        {
            return Ok(None);
        }
        private_records(&subject.root, directory, &owner).map(Some)
    }

    fn verification_file(
        &self,
        destination: VerificationFile,
    ) -> Result<(Dir, PathBuf, String), ObserverError> {
        let subject = &self.0;
        let mut parent = subject.pinned_root.directory()?;
        let mut path = subject.root.clone();
        let (components, suffix) = match destination {
            VerificationFile::Summary => ([".ai", "work-items", "active"].as_slice(), "summary"),
            VerificationFile::Evidence => ([".ai", "evidence"].as_slice(), "verification"),
        };
        for component in components {
            path.push(component);
            parent = open_cap_directory_nofollow_strict(&parent, component, &path)?;
        }
        let name = format!("{}.{suffix}.json", subject.work_item_id);
        path.push(&name);
        Ok((parent, path, name))
    }

    pub(super) fn discard_verification_stages(&self) -> Result<(), ObserverError> {
        for destination in [VerificationFile::Summary, VerificationFile::Evidence] {
            let (parent, path, name) = self.verification_file(destination)?;
            let stage = format!(".{name}.stage");
            let (private, _) = private_records(
                &self.0.root,
                &parent,
                path.parent().ok_or_else(|| ObserverError::State {
                    path: path.clone(),
                    message: "verification path has no parent".into(),
                })?,
            )?;
            for directory in [&private, &parent] {
                match directory.remove_file(&stage) {
                    Ok(()) => Ok(()),
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
                    Err(source) => Err(ObserverError::Read {
                        path: path.with_file_name(&stage),
                        source,
                    }),
                }?;
            }
        }
        Ok(())
    }

    pub(super) fn publish_single_verification_file(
        &self,
        destination: VerificationFile,
        bytes: &[u8],
    ) -> Result<(), ObserverError> {
        let subject = &self.0;
        subject.require_subject(&subject.root, &subject.work_item_id)?;
        let (parent, path, name) = self.verification_file(destination)?;
        let stage = format!(".{name}.stage");
        let (private, stage_path) = private_records(
            &subject.root,
            &parent,
            path.parent().ok_or_else(|| ObserverError::State {
                path: path.clone(),
                message: "verification path has no parent".into(),
            })?,
        )?;
        evidence_store::replace_cap_staged(
            &parent,
            &name,
            &path,
            bytes,
            (&private, &stage),
            |file| {
                #[cfg(test)]
                lifecycle::verification_file_staged();
                subject.require_subject(&subject.root, &subject.work_item_id)?;
                let (current, _, _) = self.verification_file(destination)?;
                let (current_stage, _) = private_records(
                    &subject.root,
                    &current,
                    path.parent().ok_or_else(|| ObserverError::State {
                        path: path.clone(),
                        message: "verification path has no parent".into(),
                    })?,
                )?;
                let staged = read_lock_file(&current_stage, &stage, &stage_path.join(&stage))?;
                if legacy_closeout_source::directory_identity(&path, &current)?
                    != legacy_closeout_source::directory_identity(&path, &parent)?
                    || file_identity(&path, &staged)? != file_identity(&path, file)?
                {
                    return Err(ObserverError::State {
                        path: path.clone(),
                        message: "verification staging identity changed before commit".into(),
                    });
                }
                Ok(())
            },
        )
    }

    fn decisions(&self) -> Result<(Dir, PathBuf), ObserverError> {
        let subject = &self.0;
        subject.require_subject(&subject.root, &subject.work_item_id)?;
        let ai_path = subject.root.join(".ai");
        let ai =
            open_cap_directory_nofollow_strict(&subject.pinned_root.directory()?, ".ai", &ai_path)?;
        let path = ai_path.join("decisions");
        Ok((
            open_cap_directory_nofollow_strict(&ai, "decisions", &path)?,
            path,
        ))
    }

    fn retry_predecessor_file(
        &self,
        selection: &Digest,
    ) -> Result<(Dir, String, PathBuf), ObserverError> {
        let (owner, path) = self.decisions()?;
        let (directory, path) = private_records(&self.0.root, &owner, &path)?;
        let digest = selection.to_string();
        let name = format!(
            ".retry-predecessor-{}",
            digest.trim_start_matches("sha256:")
        );
        let path = path.join(&name);
        Ok((directory, name, path))
    }

    pub(super) fn retain_retry_predecessor(
        &self,
        selection: &Digest,
        bytes: &[u8],
    ) -> Result<(), ObserverError> {
        let (directory, name, path) = self.retry_predecessor_file(selection)?;
        evidence_store::write_cap_immutable(&directory, &name, &path, bytes)?;
        Ok(())
    }

    pub(super) fn read_retry_predecessor(
        &self,
        selection: &Digest,
        size: u64,
    ) -> Result<serde_json::Value, ObserverError> {
        let (directory, name, path) = self.retry_predecessor_file(selection)?;
        let bytes = match legacy_closeout_source::read_regular_cap_bounded(
            &directory, &name, &path, size,
        ) {
            Err(ObserverError::Read { source, .. })
                if source.kind() == std::io::ErrorKind::NotFound =>
            {
                let (owner, legacy) = self.decisions()?;
                legacy_closeout_source::read_regular_cap_bounded(
                    &owner,
                    &name,
                    &legacy.join(&name),
                    size,
                )?
            }
            other => other?,
        };
        if bytes.len() as u64 != size {
            return Err(ObserverError::State {
                path,
                message: "committed retry predecessor length mismatch".into(),
            });
        }
        reject_duplicate_json_keys(&bytes).map_err(|message| ObserverError::State {
            path: path.clone(),
            message,
        })?;
        serde_json::from_slice(&bytes).map_err(|e| ObserverError::State {
            path,
            message: e.to_string(),
        })
    }

    pub(super) fn project_retry_receipt(
        &self,
        path: &Path,
        decision: &serde_json::Value,
    ) -> Result<(), ObserverError> {
        let (directory, decisions_path) = self.decisions()?;
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|_| path.parent() == Some(&decisions_path))
            .ok_or_else(|| ObserverError::State {
                path: path.into(),
                message: "invalid retry receipt path".into(),
            })?;
        let bytes = serde_json::to_vec_pretty(decision).map_err(|e| ObserverError::State {
            path: path.into(),
            message: e.to_string(),
        })?;
        let stage = format!(".{}.retry-write.stage", self.0.work_item_id);
        let (private, stage_path) = private_records(&self.0.root, &directory, &decisions_path)?;
        match private.remove_file(&stage) {
            Ok(()) => (),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
            Err(source) => {
                return Err(ObserverError::Read {
                    path: decisions_path.join(&stage),
                    source,
                });
            }
        }
        evidence_store::replace_cap_staged(
            &directory,
            name,
            path,
            &bytes,
            (&private, &stage),
            |file| {
                let (current, _) = self.decisions()?;
                let (current_private, _) =
                    private_records(&self.0.root, &current, &decisions_path)?;
                let staged = read_lock_file(&current_private, &stage, &stage_path.join(&stage))?;
                if legacy_closeout_source::directory_identity(&decisions_path, &directory)?
                    != legacy_closeout_source::directory_identity(&decisions_path, &current)?
                    || file_identity(path, file)? != file_identity(path, &staged)?
                {
                    return Err(ObserverError::State {
                        path: path.into(),
                        message: "retry receipt staging identity changed before publication".into(),
                    });
                }
                match current.symlink_metadata(name) {
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                    Err(source) => Err(ObserverError::Read {
                        path: path.into(),
                        source,
                    }),
                    Ok(_) => Err(ObserverError::State {
                        path: path.into(),
                        message: "retry receipt destination already exists".into(),
                    }),
                }
            },
        )
    }

    pub(super) fn begin_generation(
        &self,
        recording: Option<OriginalVerificationRecording>,
    ) -> Result<(), ObserverError> {
        RecordStore::open(&self.0)?.begin(recording)
    }

    pub(super) fn project_verification(
        &self,
        path: &Path,
        bytes: &[u8],
    ) -> Result<(), ObserverError> {
        RecordStore::open(&self.0)?.project(path, bytes)
    }

    pub(super) fn commit_generation(&self) -> Result<(), ObserverError> {
        RecordStore::open(&self.0)?.commit()
    }

    pub(super) fn has_committed_recording(
        &self,
        recording: &OriginalVerificationRecording,
    ) -> Result<bool, ObserverError> {
        RecordStore::open_existing(&self.0)?.has_committed_recording(recording)
    }

    pub(super) fn continue_existing_recording(
        &self,
        recording: &OriginalVerificationRecording,
    ) -> Result<bool, ObserverError> {
        RecordStore::open_existing(&self.0)?.continue_existing_recording(recording)
    }

    pub(super) fn recording_pending(&self) -> Result<bool, ObserverError> {
        self.0.verification.pending()
    }

    pub(super) fn recover_generation(&self) -> Result<(), ObserverError> {
        if !self.0.verification.pending()? {
            return Ok(());
        }
        RecordStore::open(&self.0)?.recover()
    }

    pub(super) fn begin_verification(&self) -> Result<(), ObserverError> {
        self.0.require_subject(&self.0.root, &self.0.work_item_id)?;
        self.0.verification.begin()
    }

    pub(super) fn finish_verification(&self) -> Result<(), ObserverError> {
        self.0.require_subject(&self.0.root, &self.0.work_item_id)?;
        self.0.verification.finish()
    }
}

#[cfg(unix)]
#[test]
fn final_lifecycle_owner_releases_the_lock_with_a_duplicate_descriptor_still_open() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path().canonicalize().unwrap();
    let outer = root.join("outer");
    let isolated = root.join("isolated");
    fs::create_dir_all(outer.join(".ai")).unwrap();
    fs::create_dir_all(isolated.join(".ai")).unwrap();
    let id = "WI-1-lock-release";
    let _outer_guard = acquire(&outer, id).unwrap();
    let writer = acquire(&isolated, id).unwrap();
    let descriptor = writer.0._file.try_clone().unwrap();
    let independent =
        fs::File::open(isolated.join(".ai/locks/WI-1-lock-release.lifecycle.lock")).unwrap();
    assert!(matches!(
        independent.try_lock_shared(),
        Err(std::fs::TryLockError::WouldBlock)
    ));
    drop(writer);
    read_committed(&isolated, id, |_| Ok(())).unwrap();
    drop(descriptor);
}

struct LockedSubject {
    _file: fs::File,
    verification: PublicationBoundary,
    pinned_root: legacy_closeout_source::PinnedRoot,
    lock_identity: [u64; 2],
    root: PathBuf,
    repository_id: String,
    work_item_id: String,
}
#[cfg(unix)]
impl Drop for LockedSubject {
    fn drop(&mut self) {
        let _ = self._file.unlock();
    }
}

enum PendingPublication {
    Recover,
    Hold,
    Refuse,
}

impl LockedSubject {
    fn new(
        root: &Path,
        work_item_id: &str,
        pinned_root: legacy_closeout_source::PinnedRoot,
        ai: &Dir,
        verification: PublicationBoundary,
        file: fs::File,
        pending_publication: PendingPublication,
    ) -> Result<Rc<Self>, ObserverError> {
        let subject = Rc::new(Self {
            repository_id: pinned_repository_id(root, ai)?,
            lock_identity: file_identity(root, &file)?,
            _file: file,
            verification,
            pinned_root,
            root: root.into(),
            work_item_id: work_item_id.into(),
        });
        subject.require_subject(root, work_item_id)?;
        let pending = subject.verification.pending()?;
        match publication_startup_route!(
            matches!(pending_publication, PendingPublication::Recover),
            pending
        ) {
            PublicationStartup::Committed => {}
            PublicationStartup::Recover => RecordStore::open(&subject)?.recover()?,
            PublicationStartup::Refuse
                if matches!(pending_publication, PendingPublication::Hold) => {}
            PublicationStartup::Refuse => {
                return Err(ObserverError::State {
                    path: subject.verification.path.clone(),
                    message: "verification_publication_incomplete".into(),
                });
            }
        }
        HELD_SUBJECTS.with_borrow_mut(|held| {
            held.retain(|entry| entry.strong_count() > 0);
            held.push(Rc::downgrade(&subject));
        });
        Ok(subject)
    }

    fn require_subject(&self, root: &Path, work_item_id: &str) -> Result<(), ObserverError> {
        if root != self.root || work_item_id != self.work_item_id {
            return Err(ObserverError::State {
                path: root.into(),
                message: "lifecycle_lock_subject_mismatch".into(),
            });
        }
        self.pinned_root.require_current()?;
        let root_dir = self.pinned_root.directory()?;
        let ai = open_cap_directory_nofollow_strict(&root_dir, ".ai", &root.join(".ai"))?;
        if pinned_repository_id(root, &ai)? != self.repository_id {
            return Err(ObserverError::State {
                path: root.into(),
                message: "lifecycle_lock_subject_mismatch".into(),
            });
        }
        let locks = open_cap_directory_nofollow_strict(&ai, "locks", &root.join(".ai/locks"))?;
        let lock_name = format!("{work_item_id}.lifecycle.lock");
        let file = read_lock_file(&locks, &lock_name, &root.join(".ai/locks").join(&lock_name))?;
        if file_identity(root, &file)? != self.lock_identity
            || legacy_closeout_source::directory_identity(root, &locks)?
                != legacy_closeout_source::directory_identity(root, &self.verification.directory)?
        {
            return Err(ObserverError::State {
                path: root.into(),
                message: "lifecycle_lock_identity_changed".into(),
            });
        }
        Ok(())
    }
}
fn read_lock_file(directory: &Dir, name: &str, path: &Path) -> Result<fs::File, ObserverError> {
    let mut options = cap_std::fs::OpenOptions::new();
    use cap_fs_ext::{FollowSymlinks, OpenOptionsFollowExt};
    options.read(true).follow(FollowSymlinks::No);
    #[cfg(unix)]
    {
        use cap_fs_ext::OpenOptionsExt;
        options.custom_flags(libc::O_NONBLOCK);
    }
    let file = directory
        .open_with(name, &options)
        .map_err(|source| ObserverError::Read {
            path: path.into(),
            source,
        })?
        .into_std();
    if !file
        .metadata()
        .map_err(|source| ObserverError::Read {
            path: path.into(),
            source,
        })?
        .is_file()
    {
        return Err(ObserverError::State {
            path: path.into(),
            message: "lifecycle lock must be a regular file".into(),
        });
    }
    Ok(file)
}

struct PublicationBoundary {
    directory: Dir,
    name: String,
    path: PathBuf,
}

impl PublicationBoundary {
    fn new(directory: Dir, root: &Path, work_item_id: &str) -> Self {
        let name = format!("{work_item_id}.verification-pending");
        let path = root.join(".ai/locks").join(&name);
        Self {
            directory,
            name,
            path,
        }
    }

    fn io(&self, source: std::io::Error) -> ObserverError {
        ObserverError::Read {
            path: self.path.clone(),
            source,
        }
    }

    fn pending(&self) -> Result<bool, ObserverError> {
        match self.directory.symlink_metadata(&self.name) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(self.io(error)),
            Ok(_) => Ok(true),
        }
    }

    fn require_committed(&self) -> Result<(), ObserverError> {
        if self.pending()? {
            return Err(ObserverError::State {
                path: self.path.clone(),
                message: "verification_publication_incomplete".into(),
            });
        }
        Ok(())
    }

    fn begin(&self) -> Result<(), ObserverError> {
        let mut options = CapOpenOptions::new();
        options
            .write(true)
            .create_new(true)
            .follow(FollowSymlinks::No);
        self.directory
            .open_with(&self.name, &options)
            .map(drop)
            .map_err(|error| self.io(error))
    }

    fn finish(&self) -> Result<(), ObserverError> {
        self.directory
            .remove_file(&self.name)
            .map_err(|error| self.io(error))
    }
}

#[cfg(test)]
std::thread_local! {
    pub(super) static ON_COMMITTED_READ: std::cell::RefCell<Option<Box<dyn FnOnce()>>> = const { std::cell::RefCell::new(None) };
}

fn inherited_subject(root: &Path, work_item_id: &str) -> (Option<Rc<LockedSubject>>, bool) {
    HELD_SUBJECTS.with_borrow(|held| {
        let mut live = held.iter().filter_map(Weak::upgrade);
        let existing = live
            .clone()
            .find(|s| s.root == root && s.work_item_id == work_item_id);
        (existing, live.next().is_some())
    })
}

fn shared_subject(
    root: &Path,
    work_item_id: &str,
    mode: ReadMode,
) -> Result<Option<Rc<LockedSubject>>, ObserverError> {
    let mode = public_outcome_read_mode!(PUBLIC_OUTCOME_READS.get(), mode);
    let (existing, nested) = inherited_subject(root, work_item_id);
    if let Some(subject) = existing {
        subject.require_subject(root, work_item_id)?;
        subject.verification.require_committed()?;
        return Ok(Some(subject));
    }
    let pinned_root = legacy_closeout_source::PinnedRoot::open(root)?;
    let ai_path = root.join(".ai");
    let Some(ai) = evidence_store::open_optional_cap_directory_nofollow(
        &pinned_root.directory()?,
        ".ai",
        &ai_path,
    )?
    else {
        return Ok(None);
    };
    let locks_path = ai_path.join("locks");
    let locks = if mode == ReadMode::Publishing {
        create_and_open_cap_directory(&ai, "locks", &locks_path)?
    } else {
        let Some(locks) =
            evidence_store::open_optional_cap_directory_nofollow(&ai, "locks", &locks_path)?
        else {
            return Ok(None);
        };
        locks
    };
    let name = format!("{work_item_id}.lifecycle.lock");
    let path = locks_path.join(&name);
    let boundary = PublicationBoundary::new(locks, root, work_item_id);
    let file = match read_lock_file(&boundary.directory, &name, &path) {
        Ok(file) => file,
        Err(ObserverError::Read { source, .. })
            if source.kind() == std::io::ErrorKind::NotFound =>
        {
            boundary.require_committed()?;
            if mode != ReadMode::Publishing {
                return Ok(None);
            }
            open_or_create_cap_nofollow(&boundary.directory, &name, &path)?
        }
        Err(error) => return Err(error),
    };
    if publication_read_must_try_lock!(nested, mode) {
        file.try_lock_shared().map_err(|error| match error {
            std::fs::TryLockError::WouldBlock => ObserverError::State {
                path: path.clone(),
                message: "verification_publication_busy".into(),
            },
            std::fs::TryLockError::Error(source) => ObserverError::Read {
                path: path.clone(),
                source,
            },
        })?;
    } else {
        file.lock_shared().map_err(|source| ObserverError::Read {
            path: path.clone(),
            source,
        })?;
    }
    if publication_read_can_recover!(mode) && boundary.pending()? {
        file.unlock().map_err(|source| ObserverError::Read {
            path: path.clone(),
            source,
        })?;
        if publication_read_must_try_lock!(nested, mode) {
            file.try_lock().map_err(|e| match e {
                std::fs::TryLockError::WouldBlock => ObserverError::State {
                    path: path.clone(),
                    message: "verification_publication_busy".into(),
                },
                std::fs::TryLockError::Error(source) => ObserverError::Read {
                    path: path.clone(),
                    source,
                },
            })?;
        } else {
            file.lock()
                .map_err(|source| ObserverError::Read { path, source })?;
        }
    }
    LockedSubject::new(
        root,
        work_item_id,
        pinned_root,
        &ai,
        boundary,
        file,
        if publication_read_can_recover!(mode) {
            PendingPublication::Recover
        } else if mode == ReadMode::PendingStatusHint {
            PendingPublication::Hold
        } else {
            PendingPublication::Refuse
        },
    )
    .map(Some)
}

pub(super) struct PublicationRead(Rc<LockedSubject>);

impl PublicationRead {
    pub(super) fn hold(root: &Path, work_item_id: &str) -> Result<Self, ObserverError> {
        validate_work_item_id(work_item_id)?;
        shared_subject(root, work_item_id, ReadMode::Publishing)?
            .map(Self)
            .ok_or_else(|| ObserverError::State {
                path: root.into(),
                message: "registered provider has no protocol directory".into(),
            })
    }

    pub(super) fn require_current(&self) -> Result<(), ObserverError> {
        self.0.require_subject(&self.0.root, &self.0.work_item_id)?;
        self.0.verification.require_committed()
    }
}

pub(super) fn read_committed_for_contract<T>(
    root: &Path,
    contract: &Contract,
    read: impl Fn(&Path) -> Result<T, ObserverError>,
) -> Result<T, ObserverError> {
    if contract.work_item_id.trim().is_empty() {
        return read(root);
    }
    read_committed(root, &contract.work_item_id, read)
}

std::thread_local! {
    static NONBLOCKING_COMMITTED_READS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static PUBLIC_OUTCOME_READS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(super) fn with_nonblocking_committed_reads<T>(operation: impl FnOnce() -> T) -> T {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            NONBLOCKING_COMMITTED_READS.set(self.0);
        }
    }
    let _restore = Restore(NONBLOCKING_COMMITTED_READS.replace(true));
    operation()
}

pub(super) fn read_committed<T>(
    root: &Path,
    work_item_id: &str,
    read: impl Fn(&Path) -> Result<T, ObserverError>,
) -> Result<T, ObserverError> {
    let mode = if NONBLOCKING_COMMITTED_READS.get() {
        ReadMode::Provider
    } else {
        ReadMode::Ordinary
    };
    read_view(root, work_item_id, mode, read)
}

pub(super) fn observe_retained_cleanup_record(
    root: &Path,
    work_item_id: &str,
    contract: &[u8],
    evidence: &[u8],
) -> Result<Option<[Vec<u8>; 3]>, ObserverError> {
    let Some(subject) = shared_subject(root, work_item_id, ReadMode::Provider)? else {
        return Ok(None);
    };
    let result =
        RecordStore::open_existing(&subject)?.retained_cleanup_record(contract, evidence)?;
    subject.require_subject(root, work_item_id)?;
    Ok(result)
}

pub(super) fn inspect_pending_verification_recording<T>(
    root: &Path,
    work_item_id: &str,
    authorize: impl FnOnce() -> Result<(), ObserverError>,
    inspect: impl FnOnce(&OriginalVerificationRecording) -> Result<T, ObserverError>,
) -> Result<Option<T>, ObserverError> {
    let Some(subject) = shared_subject(root, work_item_id, ReadMode::PendingStatusHint)? else {
        return Ok(None);
    };
    authorize()?;
    if !subject.verification.pending()? {
        return Ok(None);
    }
    let recorded = RecordStore::open_existing(&subject)?.bound_pending_recording()?;
    let result = recorded.as_ref().map(inspect).transpose()?;
    subject.require_subject(root, work_item_id)?;
    Ok(result)
}

pub(super) fn observe_committed_status<T>(
    root: &Path,
    work_item_id: &str,
    read: impl Fn(&Path) -> Result<T, ObserverError>,
) -> Result<T, ObserverError> {
    read_view(root, work_item_id, ReadMode::PublicStatus, read).map_err(|error| match error {
        ObserverError::State { path, message } if message == "verification_publication_incomplete" => {
            ObserverError::State {
                path,
                message: "verification_publication_pending (verification_publication_incomplete): preserve the journal; resume the exact original verification recording or recovery only with current authorization and the retained receipt; do not rerun verification from status".into(),
            }
        }
        ObserverError::State { path, message } if message == "verification_publication_busy" => {
            ObserverError::State {
                path,
                message: "verification_publication_busy: a current lifecycle writer holds the lock; recheck status after it releases the lock; do not resend the operation".into(),
            }
        }
        error => error,
    })
}

pub(super) fn observe_committed_outcome<T>(
    root: &Path,
    work_item_id: &str,
    read: impl Fn(&Path) -> Result<T, ObserverError>,
) -> Result<T, ObserverError> {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            PUBLIC_OUTCOME_READS.set(self.0);
        }
    }
    let _restore = Restore(PUBLIC_OUTCOME_READS.replace(true));
    read_view(root, work_item_id, ReadMode::PublicOutcome, read).map_err(|error| match error {
        ObserverError::State { message, .. } if message == "verification_publication_incomplete" => {
            ObserverError::State {
                path: PathBuf::from(".ai/locks"),
                message: format!("verification_publication_pending: Outcome for {work_item_id} is not committed; preserve the journal and resume the exact original verification recording or recovery only with current authorization and the retained receipt; do not rerun verification from Outcome"),
            }
        }
        ObserverError::State { message, .. } if message == "verification_publication_busy" => {
            ObserverError::State {
                path: PathBuf::from(".ai/locks"),
                message: format!("verification_publication_busy: Outcome for {work_item_id} is temporarily unavailable while a current lifecycle writer holds a required lock; recheck Outcome or work-item status after it releases the lock; do not resend the operation"),
            }
        }
        error => error,
    })
}

pub(super) fn read_committed_without_repair<T>(
    root: &Path,
    work_item_id: &str,
    read: impl FnOnce(&Path) -> Result<T, ObserverError>,
) -> Result<T, ObserverError> {
    validate_work_item_id(work_item_id)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let subject =
        shared_subject(&root, work_item_id, ReadMode::CommittedOnly)?.ok_or_else(|| {
            ObserverError::State {
                path: root
                    .join(".ai/locks")
                    .join(format!("{work_item_id}.lifecycle.lock")),
                message: "batch_ledger_committed_read_lock_missing".into(),
            }
        })?;
    let message = match ordinary_finish::observe(&root, work_item_id, None)? {
        ordinary_finish::Observation::Absent | ordinary_finish::Observation::Complete => None,
        ordinary_finish::Observation::Pending => {
            Some("ordinary_finish_publication_pending: resume the exact native finish")
        }
        ordinary_finish::Observation::Invalidated => Some(ordinary_finish::INVALIDATED),
    };
    if let Some(message) = message {
        return Err(ObserverError::State {
            path: root,
            message: message.into(),
        });
    }
    let value = read(&root)?;
    subject.require_subject(&root, work_item_id)?;
    subject.verification.require_committed()?;
    Ok(value)
}

pub(super) fn read_provider<T>(
    root: &Path,
    work_item_id: &str,
    read: impl Fn(&Path) -> Result<T, ObserverError>,
) -> Result<T, ObserverError> {
    read_view(root, work_item_id, ReadMode::Provider, read)
}

fn read_view<T>(
    root: &Path,
    work_item_id: &str,
    mode: ReadMode,
    read: impl Fn(&Path) -> Result<T, ObserverError>,
) -> Result<T, ObserverError> {
    validate_work_item_id(work_item_id)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let open = || shared_subject(&root, work_item_id, mode);
    let guard = match open()? {
        Some(guard) => guard,
        None => {
            let legacy = read(&root);
            let Some(guard) = open()? else {
                return legacy;
            };
            guard
        }
    };
    #[cfg(test)]
    if let Some(hook) = ON_COMMITTED_READ.take() {
        hook();
    }
    let value = read(&root)?;
    guard.require_subject(&root, work_item_id)?;
    Ok(value)
}

pub(super) fn acquire(
    root: &Path,
    work_item_id: &str,
) -> Result<LifecycleLockGuard, ObserverError> {
    acquire_for(root, work_item_id, WriterPurpose::Competing)
}

pub(super) fn acquire_for(
    root: &Path,
    work_item_id: &str,
    purpose: WriterPurpose,
) -> Result<LifecycleLockGuard, ObserverError> {
    if inherited_subject(root, work_item_id).0.is_some() {
        return Err(ObserverError::State {
            path: root.into(),
            message: "lifecycle_lock_reentrant_write".into(),
        });
    }
    let pinned_root = legacy_closeout_source::PinnedRoot::open(root)?;
    let root_dir = pinned_root.directory()?;
    let ai_path = root.join(".ai");
    let ai = open_cap_directory_nofollow_strict(&root_dir, ".ai", &ai_path)?;
    let locks_path = ai_path.join("locks");
    let locks = create_and_open_cap_directory(&ai, "locks", &locks_path)?;
    let lock_name = format!("{work_item_id}.lifecycle.lock");
    let lock_path = locks_path.join(&lock_name);
    let lock = open_or_create_cap_nofollow(&locks, &lock_name, &lock_path)?;
    let optional_observation = purpose == WriterPurpose::OptionalCleanupObservation;
    if optional_observation {
        lock.try_lock().map_err(|error| match error {
            std::fs::TryLockError::WouldBlock => ObserverError::State {
                path: lock_path.clone(),
                message: "optional_cleanup_observation_writer_busy".into(),
            },
            std::fs::TryLockError::Error(source) => ObserverError::Read {
                path: lock_path.clone(),
                source,
            },
        })?;
    } else {
        wait_for_writer_lock(&lock, &lock_path, work_item_id)?;
    }
    let boundary = PublicationBoundary::new(locks, root, work_item_id);
    let parallel_coordination = retain_pending_during_parallel_coordination!(purpose);
    let authority_only = optional_observation
        || parallel_coordination
        || retain_pending_during_authority_termination!(purpose);
    let subject = LockedSubject::new(
        root,
        work_item_id,
        pinned_root,
        &ai,
        boundary,
        lock,
        if authority_only {
            PendingPublication::Hold
        } else {
            PendingPublication::Recover
        },
    )?;
    if matches!(purpose, WriterPurpose::Competing) {
        ordinary_finish::competing(&subject)?;
    } else if parallel_coordination {
        let pending_recovery = subject.verification.pending()?
            || !matches!(
                ordinary_finish::observe(root, work_item_id, None)?,
                ordinary_finish::Observation::Absent | ordinary_finish::Observation::Complete
            );
        if pending_recovery {
            return Err(ObserverError::State {
                path: subject.verification.path.clone(),
                message: "parallel_scope_writer_pending_recovery: inspect the original Work Item and use the exact admitted verification recording or finish recovery; acquiring a slot never repairs pending publication".into(),
            });
        }
    }
    Ok(LifecycleLockGuard(subject))
}
pub(super) fn acquire_for_existing_recording(
    root: &Path,
    work_item_id: &str,
) -> Result<LifecycleLockGuard, ObserverError> {
    let unavailable = || {
        ObserverError::State {
        path: root.join(".ai/locks"),
        message: "verification_record_recovery_attempt_unavailable: no existing verification lifecycle lock".into(),
    }
    };
    acquire_existing_nonrepairing_writer(root, work_item_id, unavailable)
}

fn acquire_existing_nonrepairing_writer(
    root: &Path,
    work_item_id: &str,
    unavailable: impl Fn() -> ObserverError,
) -> Result<LifecycleLockGuard, ObserverError> {
    let (existing, nested) = inherited_subject(root, work_item_id);
    if existing.is_some() || nested {
        return Err(unavailable());
    }
    let pinned_root = legacy_closeout_source::PinnedRoot::open(root)?;
    let ai_path = root.join(".ai");
    let ai = open_cap_directory_nofollow_strict(&pinned_root.directory()?, ".ai", &ai_path)?;
    let locks = open_cap_directory_nofollow_strict(&ai, "locks", &ai_path.join("locks"))?;
    let name = format!("{work_item_id}.lifecycle.lock");
    let path = ai_path.join("locks").join(&name);
    let lock = match read_lock_file(&locks, &name, &path) {
        Ok(lock) => lock,
        Err(ObserverError::Read { source, .. })
            if source.kind() == std::io::ErrorKind::NotFound =>
        {
            return Err(unavailable());
        }
        Err(error) => return Err(error),
    };
    wait_for_writer_lock(&lock, &path, work_item_id)?;
    let boundary = PublicationBoundary::new(locks, root, work_item_id);
    LockedSubject::new(
        root,
        work_item_id,
        pinned_root,
        &ai,
        boundary,
        lock,
        PendingPublication::Hold,
    )
    .map(LifecycleLockGuard)
}

mod writer_wait_measurement;
pub use writer_wait_measurement::{WriterWaitCapture, WriterWaitSample, collect_writer_waits};

const LIFECYCLE_WRITER_WAIT_LIMIT: Duration = Duration::from_secs(10);
const LIFECYCLE_WRITER_POLL_SLICE: Duration = Duration::from_millis(5);

fn wait_for_writer_lock(
    file: &fs::File,
    path: &Path,
    work_item_id: &str,
) -> Result<(), ObserverError> {
    let started = Instant::now();
    let mut contended = false;
    let result = wait_for_writer_lock_inner(file, path, work_item_id, started, &mut contended);
    writer_wait_measurement::record(|| WriterWaitSample {
        elapsed: started.elapsed(),
        contended,
        acquired: result.is_ok(),
    });
    result
}

fn wait_for_writer_lock_inner(
    file: &fs::File,
    path: &Path,
    work_item_id: &str,
    started: Instant,
    contended: &mut bool,
) -> Result<(), ObserverError> {
    #[cfg(test)]
    let budget = writer_admission_tests::WRITER_WAIT_LIMIT
        .get()
        .unwrap_or(LIFECYCLE_WRITER_WAIT_LIMIT);
    #[cfg(not(test))]
    let budget = LIFECYCLE_WRITER_WAIT_LIMIT;

    let busy = || ObserverError::State {
        path: Path::new(".ai/locks").join(format!("{work_item_id}.lifecycle.lock")),
        message: format!(
            "lifecycle_writer_busy: {work_item_id} is held by another lifecycle operation; use work-item status to observe it and retry the same operation after the existing owner releases the lock"
        ),
    };
    loop {
        let observation = match file.try_lock() {
            Ok(()) => WriterAttempt::Acquired,
            Err(std::fs::TryLockError::WouldBlock) => {
                *contended = true;
                #[cfg(test)]
                writer_admission_tests::notify_occupied();
                WriterAttempt::Occupied
            }
            Err(std::fs::TryLockError::Error(source)) => {
                return Err(ObserverError::Read {
                    path: path.into(),
                    source,
                });
            }
        };
        let remaining = budget.saturating_sub(started.elapsed());
        match writer_wait_route!(observation, !remaining.is_zero()) {
            WriterWaitRoute::Proceed => return Ok(()),
            WriterWaitRoute::Busy => return Err(busy()),
            WriterWaitRoute::Retry => {
                std::thread::sleep(remaining.min(LIFECYCLE_WRITER_POLL_SLICE));
                if started.elapsed() >= budget {
                    return Err(busy());
                }
            }
        }
    }
}

fn pinned_repository_id(root: &Path, ai: &Dir) -> Result<String, ObserverError> {
    let bytes = legacy_closeout_source::read_regular_cap_bounded(
        ai,
        "cockpit.toml",
        &root.join(".ai/cockpit.toml"),
        4 * 1024 * 1024,
    );
    let id = bytes
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .and_then(|text| toml::from_str::<RepositoryConfig>(&text).ok())
        .and_then(|config| config.repository_id.parse::<Digest>().ok())
        .unwrap_or_else(|| path_derived_repository_id(root));
    Ok(id.to_string())
}
fn file_identity(path: &Path, file: &fs::File) -> Result<[u64; 2], ObserverError> {
    use cap_fs_ext::MetadataExt;
    let clone = file.try_clone().map_err(|source| ObserverError::Read {
        path: path.into(),
        source,
    })?;
    let metadata = cap_std::fs::File::from_std(clone)
        .metadata()
        .map_err(|source| ObserverError::Read {
            path: path.into(),
            source,
        })?;
    Ok([metadata.dev(), metadata.ino()])
}
