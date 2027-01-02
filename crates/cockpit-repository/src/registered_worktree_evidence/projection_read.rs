use crate::{
    ObserverError,
    legacy_closeout_source::{PinnedRoot, directory_identity},
};
#[cfg(unix)]
use cap_fs_ext::MetadataExt;
use cap_fs_ext::{FollowSymlinks, OpenOptionsFollowExt};
use cap_std::fs::{Dir, Metadata, OpenOptions};
use std::ffi::OsString;
use std::{
    io::{self, Read},
    path::{Component, Path, PathBuf},
};

pub(crate) struct ProjectionRoot {
    canonical: PathBuf,
    pin: PinnedRoot,
    directory: Dir,
}

pub(crate) enum ReadError {
    Io(io::Error),
    NotRegular,
    TooLarge,
}

impl std::fmt::Debug for ReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(error) => f.debug_tuple("Io").field(error).finish(),
            Self::NotRegular => f.write_str("NotRegular"),
            Self::TooLarge => f.write_str("TooLarge"),
        }
    }
}

impl From<io::Error> for ReadError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

fn uncertain(error: io::Error) -> io::Error {
    if error.kind() == io::ErrorKind::NotFound {
        io::Error::other(error)
    } else {
        error
    }
}

fn root_error(error: ObserverError) -> io::Error {
    match error {
        ObserverError::Read { source, .. } => uncertain(source),
        other => io::Error::other(other),
    }
}

fn check_relative(path: &Path) -> io::Result<()> {
    if path.as_os_str().is_empty()
        || !path
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "expected a repository-relative entry",
        ));
    }
    Ok(())
}

fn inspect(metadata: &Metadata, limit: Option<usize>) -> Result<(), ReadError> {
    if !metadata.is_file() || metadata.file_type().is_symlink() {
        return Err(ReadError::NotRegular);
    }
    if limit.is_some_and(|n| metadata.len() > n as u64) {
        return Err(ReadError::TooLarge);
    }
    Ok(())
}

fn names(
    entries: impl Iterator<Item = io::Result<cap_std::fs::DirEntry>>,
) -> Vec<io::Result<OsString>> {
    entries
        .map(|entry| entry.map(|item| item.file_name()))
        .collect()
}

#[cfg(test)]
thread_local! {
    static QUERY_OPENS: std::cell::RefCell<Option<Vec<PathBuf>>> = const { std::cell::RefCell::new(None) };
}

impl ProjectionRoot {
    #[cfg(test)]
    pub(crate) fn observe_query_opens<T>(query: impl FnOnce() -> T) -> (T, Vec<PathBuf>) {
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                QUERY_OPENS.set(None);
            }
        }

        assert!(QUERY_OPENS.with_borrow(Option::is_none));
        QUERY_OPENS.set(Some(Vec::new()));
        let _reset = Reset;
        let result = query();
        let opens = QUERY_OPENS.take().expect("active query observation");
        (result, opens)
    }

    pub(crate) fn open(root: &Path) -> io::Result<Self> {
        Self::open_checked(root).map_err(root_error)
    }

    fn open_checked(root: &Path) -> Result<Self, ObserverError> {
        #[cfg(test)]
        QUERY_OPENS.with_borrow_mut(|opens| {
            if let Some(paths) = opens {
                paths.push(root.to_path_buf());
            }
        });
        let canonical = root.to_path_buf();
        let pin = PinnedRoot::open(&canonical)?;
        let directory = pin.directory()?;
        pin.require_current()?;
        Ok(Self {
            canonical,
            pin,
            directory,
        })
    }

    pub(crate) fn open_for_project_config(root: &Path) -> Result<Self, ObserverError> {
        crate::tracked_development_base::check_project_config_path(root)?;
        Self::open_checked(root)
    }

    pub(crate) fn read_project_config(&self) -> Result<Option<String>, ObserverError> {
        use crate::tracked_development_base::{
            project_config_directory_present, read_project_config_from_root,
        };

        let root = self.canonical_path();
        let present = project_config_directory_present(
            root,
            self.directory
                .symlink_metadata(".ai")
                .map(|meta| meta.file_type().is_dir()),
        )?;
        let config = if present {
            read_project_config_from_root(root, &self.directory)?
        } else {
            None
        };
        self.pin.require_current()?;
        Ok(config)
    }

    pub(crate) fn canonical_path(&self) -> &Path {
        &self.canonical
    }

    fn observe<T, E: From<io::Error>>(
        &self,
        relative: &Path,
        read: impl FnOnce(&Dir) -> Result<T, E>,
    ) -> Result<T, E> {
        check_relative(relative)?;
        self.pin.require_current().map_err(root_error)?;
        let result = read(&self.directory);
        self.pin.require_current().map_err(root_error)?;
        result
    }

    #[cfg(test)]
    pub(crate) fn metadata(&self, relative: &Path) -> io::Result<Option<Metadata>> {
        self.observe(relative, |root| match root.symlink_metadata(relative) {
            Ok(meta) => Ok(Some(meta)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        })
    }

    pub(crate) fn read_regular(
        &self,
        relative: &Path,
        limit: Option<usize>,
    ) -> Result<Vec<u8>, ReadError> {
        self.observe(relative, |root| {
            let before = root.symlink_metadata(relative)?;
            inspect(&before, limit)?;
            let mut options = OpenOptions::new();
            options.read(true).follow(FollowSymlinks::No);
            #[cfg(unix)]
            {
                use cap_fs_ext::OpenOptionsExt;
                options.custom_flags(libc::O_NONBLOCK);
            }
            let mut file = root.open_with(relative, &options)?;
            let opened = file.metadata()?;
            inspect(&opened, limit)?;
            #[cfg(unix)]
            if (before.dev(), before.ino()) != (opened.dev(), opened.ino()) {
                return Err(io::Error::other("projection input identity changed").into());
            }
            #[cfg(windows)]
            let identity = super::file_identity(&file.try_clone()?.into_std())?;
            let mut bytes = Vec::new();
            if let Some(max) = limit {
                let count = (max as u64).checked_add(1).ok_or(ReadError::TooLarge)?;
                Read::by_ref(&mut file)
                    .take(count)
                    .read_to_end(&mut bytes)?;
                if bytes.len() > max {
                    return Err(ReadError::TooLarge);
                }
            } else {
                file.read_to_end(&mut bytes)?;
            }
            let current = root.symlink_metadata(relative).map_err(uncertain)?;
            inspect(&current, limit)?;
            #[cfg(unix)]
            let same = (current.dev(), current.ino()) == (opened.dev(), opened.ino());
            #[cfg(windows)]
            let same = identity
                == super::file_identity(
                    &root
                        .open_with(relative, &options)
                        .map_err(uncertain)?
                        .into_std(),
                )?;
            #[cfg(not(any(unix, windows)))]
            let same = false;
            if !same {
                return Err(io::Error::other("projection input identity changed").into());
            }
            Ok(bytes)
        })
    }

    pub(crate) fn entry_names(&self, relative: &Path) -> io::Result<Vec<io::Result<OsString>>> {
        self.observe(relative, |root| {
            let path = self.canonical_path().join(relative);
            let dir = root.open_dir(relative)?;
            let before = directory_identity(&path, &dir).map_err(root_error)?;
            let result = dir.entries().map(names).map_err(uncertain);
            let after = root.open_dir(relative).map_err(uncertain)?;
            if before != directory_identity(&path, &after).map_err(root_error)? {
                return Err(io::Error::other("projection directory identity changed"));
            }
            result
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    fn fixture() -> (tempfile::TempDir, ProjectionRoot) {
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir(tmp.path().join("docs")).unwrap();
        fs::write(tmp.path().join("docs/item"), "行\r\n").unwrap();
        fs::write(tmp.path().join("docs/empty"), []).unwrap();
        let reader = ProjectionRoot::open(&tmp.path().canonicalize().unwrap()).unwrap();
        (tmp, reader)
    }
    #[test]
    fn root_display_and_relative_read() {
        let (tmp, reader) = fixture();
        assert_eq!(reader.canonical_path(), tmp.path().canonicalize().unwrap());
        assert_eq!(
            reader
                .read_regular(Path::new("docs/item"), Some(10))
                .unwrap(),
            "行\r\n".as_bytes()
        );
        let error = root_error(ObserverError::Read {
            path: tmp.path().into(),
            source: io::ErrorKind::NotFound.into(),
        });
        assert_eq!(error.kind(), io::ErrorKind::Other);
        assert!(error.get_ref().is_some());
    }
    #[test]
    fn metadata_missing_and_present() {
        let (_tmp, reader) = fixture();
        assert!(
            reader
                .metadata(Path::new("docs/missing"))
                .unwrap()
                .is_none()
        );
        assert_eq!(
            reader
                .metadata(Path::new("docs/empty"))
                .unwrap()
                .unwrap()
                .len(),
            0
        );
        assert!(matches!(
            reader.read_regular(Path::new("docs"), None),
            Err(ReadError::NotRegular)
        ));
        assert!(
            matches!(reader.read_regular(Path::new("docs/missing"),None),Err(ReadError::Io(e)) if e.kind()==io::ErrorKind::NotFound)
        );
        assert_eq!(
            uncertain(io::ErrorKind::InvalidData.into()).kind(),
            io::ErrorKind::InvalidData
        );
    }
    #[test]
    fn bounded_bytes_exact_and_excess() {
        let (tmp, reader) = fixture();
        let path = Path::new("docs/bound");
        let limit = 1_048_576;
        let bytes = vec![42u8; limit];
        fs::write(tmp.path().join(path), &bytes).unwrap();
        assert_eq!(reader.read_regular(path, Some(limit)).unwrap(), bytes);
        assert!(matches!(
            reader.read_regular(path, Some(limit - 1)),
            Err(ReadError::TooLarge)
        ));
        assert!(
            reader
                .read_regular(Path::new("docs/empty"), Some(0))
                .unwrap()
                .is_empty()
        );
    }
    #[test]
    fn unbounded_bytes_preserve_content() {
        let (tmp, reader) = fixture();
        let bytes = vec![255u8; 1_048_577];
        let path = Path::new("docs/bytes");
        fs::write(tmp.path().join(path), &bytes).unwrap();
        assert_eq!(reader.read_regular(path, None).unwrap(), bytes);
    }
    #[test]
    fn directory_names_and_missing() {
        let (_tmp, reader) = fixture();
        let mut list = reader
            .entry_names(Path::new("docs"))
            .unwrap()
            .into_iter()
            .collect::<io::Result<Vec<_>>>()
            .unwrap();
        list.sort();
        assert_eq!(list, [OsString::from("empty"), OsString::from("item")]);
        assert_eq!(
            reader.entry_names(Path::new("missing")).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
    }
    #[test]
    fn held_directory_names_and_reads_use_the_same_root() {
        let (tmp, reader) = fixture();
        let relative = Path::new("docs");
        let mut entries = reader
            .entry_names(relative)
            .unwrap()
            .into_iter()
            .collect::<io::Result<Vec<_>>>()
            .unwrap();
        entries.sort();
        assert_eq!(entries, [OsString::from("empty"), OsString::from("item")]);
        assert_eq!(
            reader
                .read_regular(&relative.join(&entries[1]), Some(10))
                .unwrap(),
            "行\r\n".as_bytes()
        );
        assert_eq!(
            reader.entry_names(Path::new("absent")).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
        assert!(reader.entry_names(Path::new("docs/item")).is_err());
        let outside = tempfile::tempdir().unwrap();
        fs::write(outside.path().join("ordinary"), b"unchanged").unwrap();
        assert!(reader.entry_names(outside.path()).is_err());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("docs", tmp.path().join("linked_docs")).unwrap();
            let mut linked = reader
                .entry_names(Path::new("linked_docs"))
                .unwrap()
                .into_iter()
                .collect::<io::Result<Vec<_>>>()
                .unwrap();
            linked.sort();
            assert_eq!(linked, entries);
            std::os::unix::fs::symlink(outside.path(), tmp.path().join("outside_docs")).unwrap();
            assert!(reader.entry_names(Path::new("outside_docs")).is_err());
        }
        assert_eq!(
            fs::read(outside.path().join("ordinary")).unwrap(),
            b"unchanged"
        );
        assert_eq!(
            fs::read(tmp.path().join("docs/item")).unwrap(),
            "行\r\n".as_bytes()
        );
    }
    #[test]
    fn entry_error_is_preserved() {
        let entries = names(std::iter::once(Err(io::Error::other("fixture"))));
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].as_ref().unwrap_err().to_string(), "fixture");
    }
    #[test]
    fn observations_leave_fixture_unchanged() {
        let (tmp, reader) = fixture();
        let snapshot = || {
            fs::read_dir(tmp.path().join("docs"))
                .unwrap()
                .map(|e| {
                    let e = e.unwrap();
                    (e.file_name(), fs::read(e.path()).unwrap())
                })
                .collect::<std::collections::BTreeMap<_, _>>()
        };
        let before = snapshot();
        reader
            .entry_names(Path::new("docs"))
            .unwrap()
            .into_iter()
            .collect::<io::Result<Vec<_>>>()
            .unwrap();
        reader.read_regular(Path::new("docs/item"), None).unwrap();
        reader.metadata(Path::new("docs/empty")).unwrap();
        assert_eq!(snapshot(), before);
    }
}
