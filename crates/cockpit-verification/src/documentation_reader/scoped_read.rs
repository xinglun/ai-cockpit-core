#[cfg(test)]
use cap_fs_ext::{DirExt, FollowSymlinks, OpenOptionsFollowExt};
#[cfg(test)]
use cap_std::fs::Metadata;
use cap_std::fs::{Dir, OpenOptions};
use std::{
    io::{self, Read},
    path::{Component, Path},
};

pub(crate) struct DocumentRead<'a> {
    root: &'a Dir,
}

#[cfg(test)]
#[derive(Debug)]
pub(crate) enum SourceReadError {
    InvalidReference,
    Alias,
    NotRegular,
    TooLarge,
    Io(io::Error),
}

#[cfg(test)]
impl From<io::Error> for SourceReadError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

fn relative(path: &Path) -> bool {
    !path.as_os_str().is_empty()
        && path
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
}

fn check_path(path: &Path) -> io::Result<()> {
    if relative(path) {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "expected a relative document path",
        ))
    }
}

#[cfg(test)]
fn check_source(meta: &Metadata, max: u64) -> Result<(), SourceReadError> {
    if meta.file_type().is_symlink() {
        return Err(SourceReadError::Alias);
    }
    if !meta.is_file() {
        return Err(SourceReadError::NotRegular);
    }
    if meta.len() > max {
        return Err(SourceReadError::TooLarge);
    }
    Ok(())
}

fn options() -> OpenOptions {
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use cap_fs_ext::OpenOptionsExt;
        opts.custom_flags(libc::O_NONBLOCK);
    }
    opts
}

impl<'a> DocumentRead<'a> {
    pub(crate) fn borrow(root: &'a Dir) -> Self {
        Self { root }
    }

    #[cfg(test)]
    pub(crate) fn entry_metadata(&self, path: &Path) -> io::Result<Option<Metadata>> {
        check_path(path)?;
        match self.root.symlink_metadata(path) {
            Ok(m) => Ok(Some(m)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    pub(crate) fn read_text(&self, path: &Path) -> io::Result<String> {
        check_path(path)?;
        let mut file = self.root.open_with(path, &options())?;
        if !file.metadata()?.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "expected a regular document",
            ));
        }
        let mut text = String::new();
        file.read_to_string(&mut text)?;
        Ok(text)
    }

    #[cfg(test)]
    pub(crate) fn read_rust_source(
        &self,
        path: &Path,
        maximum_bytes: u64,
    ) -> Result<String, SourceReadError> {
        if !relative(path) {
            return Err(SourceReadError::InvalidReference);
        }
        let mut dir = self.root.try_clone()?;
        let mut parts = path.components().peekable();
        while let Some(Component::Normal(name)) = parts.next() {
            let meta = dir.symlink_metadata(name)?;
            if meta.file_type().is_symlink() {
                return Err(SourceReadError::Alias);
            }
            if parts.peek().is_some() {
                dir = dir.open_dir_nofollow(name)?;
                #[cfg(windows)]
                {
                    use std::os::windows::fs::MetadataExt;
                    if dir
                        .try_clone()?
                        .into_std_file()
                        .metadata()?
                        .file_attributes()
                        & 0x400
                        != 0
                    {
                        return Err(SourceReadError::Alias);
                    }
                }
                continue;
            }
            check_source(&meta, maximum_bytes)?;
            let file = dir.open_with(name, options().follow(FollowSymlinks::No))?;
            let opened = file.metadata()?;
            check_source(&opened, maximum_bytes)?;
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                if file.try_clone()?.into_std().metadata()?.file_attributes() & 0x400 != 0 {
                    return Err(SourceReadError::Alias);
                }
            }
            #[cfg(unix)]
            {
                use cap_fs_ext::MetadataExt;
                if (meta.dev(), meta.ino()) != (opened.dev(), opened.ino()) {
                    return Err(io::Error::other("source identity changed").into());
                }
            }
            let n = maximum_bytes
                .checked_add(1)
                .ok_or(SourceReadError::TooLarge)?;
            let mut bytes = Vec::new();
            file.take(n).read_to_end(&mut bytes)?;
            if bytes.len() as u64 > maximum_bytes {
                return Err(SourceReadError::TooLarge);
            }
            return String::from_utf8(bytes)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e).into());
        }
        Err(SourceReadError::InvalidReference)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    fn fixture() -> (tempfile::TempDir, Dir) {
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir(tmp.path().join("docs")).unwrap();
        fs::write(tmp.path().join("docs/a.md"), "行\r\nnext\r").unwrap();
        fs::write(tmp.path().join("empty"), []).unwrap();
        let mut open = fs::OpenOptions::new();
        open.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            open.custom_flags(0x02000000);
        }
        let dir = Dir::from_std_file(open.open(tmp.path()).unwrap());
        (tmp, dir)
    }
    #[test]
    fn borrowed_root_reads_nested_text() {
        let (_tmp, dir) = fixture();
        let reader = DocumentRead::borrow(&dir);
        assert_eq!(
            reader.read_text(Path::new("docs/a.md")).unwrap(),
            "行\r\nnext\r"
        );
        assert_eq!(dir.read("empty").unwrap(), Vec::<u8>::new());
    }
    #[test]
    fn metadata_distinguishes_absent_and_empty() {
        let (_tmp, dir) = fixture();
        let reader = DocumentRead::borrow(&dir);
        assert!(
            reader
                .entry_metadata(Path::new("missing"))
                .unwrap()
                .is_none()
        );
        assert_eq!(
            reader
                .entry_metadata(Path::new("empty"))
                .unwrap()
                .unwrap()
                .len(),
            0
        );
    }
    #[test]
    fn read_errors_stay_errors() {
        let (_tmp, dir) = fixture();
        let reader = DocumentRead::borrow(&dir);
        assert_eq!(
            reader.read_text(Path::new("missing")).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
        assert!(
            matches!(reader.read_rust_source(Path::new("missing"),100),Err(SourceReadError::Io(e)) if e.kind()==io::ErrorKind::NotFound)
        );
        assert!(matches!(
            reader.read_rust_source(Path::new("docs"), 100),
            Err(SourceReadError::NotRegular)
        ));
    }
    #[test]
    fn utf8_and_line_endings_are_preserved() {
        let (tmp, dir) = fixture();
        let reader = DocumentRead::borrow(&dir);
        let path = Path::new("docs/source.rs");
        fs::write(tmp.path().join(path), "fn 例() {}\r\n").unwrap();
        assert_eq!(
            reader.read_rust_source(path, 100).unwrap(),
            "fn 例() {}\r\n"
        );
        fs::write(tmp.path().join("invalid"), [0xff]).unwrap();
        assert_eq!(
            reader.read_text(Path::new("invalid")).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
    }
    #[test]
    fn rust_source_exact_bound_and_excess() {
        let (tmp, dir) = fixture();
        let reader = DocumentRead::borrow(&dir);
        let path = Path::new("docs/code.rs");
        let bytes = " ".repeat(1_048_576);
        fs::write(tmp.path().join(path), &bytes).unwrap();
        assert_eq!(reader.read_rust_source(path, 1_048_576).unwrap(), bytes);
        assert!(matches!(
            reader.read_rust_source(path, 1_048_575),
            Err(SourceReadError::TooLarge)
        ));
    }
    #[test]
    fn observations_preserve_input_tree() {
        let (tmp, dir) = fixture();
        let snapshot = || {
            let mut names = fs::read_dir(tmp.path())
                .unwrap()
                .map(|e| e.unwrap().file_name())
                .collect::<Vec<_>>();
            names.sort();
            (
                names,
                fs::read(tmp.path().join("docs/a.md")).unwrap(),
                fs::read(tmp.path().join("empty")).unwrap(),
            )
        };
        let before = snapshot();
        let reader = DocumentRead::borrow(&dir);
        reader.entry_metadata(Path::new("empty")).unwrap();
        reader.read_text(Path::new("docs/a.md")).unwrap();
        reader.read_rust_source(Path::new("empty"), 1).unwrap();
        assert_eq!(before, snapshot());
    }
}
