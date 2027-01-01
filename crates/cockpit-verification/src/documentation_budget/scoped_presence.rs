use cap_std::fs::{Dir, Metadata, MetadataExt};
use std::{
    ffi::OsStr,
    io,
    path::{Component, Path, PathBuf},
};

pub(super) enum Presence<T> {
    Present(T),
    ConfirmedAbsent,
    Unresolved(io::Error),
}

fn same(a: &Metadata, b: &Metadata) -> io::Result<()> {
    if a.dev() == b.dev() && a.ino() == b.ino() && a.file_type() == b.file_type() {
        Ok(())
    } else {
        Err(io::Error::other("document identity could not be confirmed"))
    }
}

// Native lookup determines name equivalence. A complete enumeration and a
// second lookup on that same parent corroborate only a missing component.
fn component(parent: &Dir, name: &OsStr) -> io::Result<Option<Metadata>> {
    let missing = match parent.symlink_metadata(name) {
        Ok(meta) => return Ok(Some(meta)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => error,
        Err(error) => return Err(error),
    };
    for entry in parent.entries()? {
        if entry?.file_name() == name {
            return Err(missing);
        }
    }
    match parent.symlink_metadata(name) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
        Ok(_) => Err(missing),
    }
}

fn confirm_parent(root: &Dir, parent: &Dir, prefix: &Path, initial: &Metadata) -> io::Result<()> {
    if !prefix.as_os_str().is_empty() {
        same(&parent.dir_metadata()?, &root.metadata(prefix)?)?;
    }
    same(initial, &root.dir_metadata()?)
}

fn inspect(root: &Dir, relative: &Path) -> io::Result<Option<Metadata>> {
    if relative.as_os_str().is_empty()
        || relative
            .components()
            .any(|c| !matches!(c, Component::Normal(_)))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "expected a relative document path",
        ));
    }
    let initial = root.dir_metadata()?;
    let mut prefix = PathBuf::new();
    let mut held = None;
    let mut parts = relative.components().peekable();
    while let Some(part) = parts.next() {
        let parent = held.as_ref().unwrap_or(root);
        let name = part.as_os_str();
        let found = component(parent, name);
        let parent_check = confirm_parent(root, parent, &prefix, &initial);
        let found = found?;
        parent_check?;
        let Some(meta) = found else {
            return Ok(None);
        };
        prefix.push(name);
        same(&meta, &root.symlink_metadata(&prefix)?)?;
        if parts.peek().is_none() {
            same(&initial, &root.dir_metadata()?)?;
            return Ok(Some(meta));
        }
        // Resolve intermediate components from the original scope, retaining
        // the actual parent handle for the next component's observation.
        let next = root.open_dir(&prefix)?;
        same(&next.dir_metadata()?, &root.metadata(&prefix)?)?;
        same(&meta, &root.symlink_metadata(&prefix)?)?;
        held = Some(next);
    }
    Err(io::Error::other("no document component"))
}

pub(super) fn entry_presence(directory: &Dir, relative: &Path) -> Presence<Metadata> {
    match inspect(directory, relative) {
        Ok(Some(meta)) => Presence::Present(meta),
        Ok(None) => Presence::ConfirmedAbsent,
        Err(error) => Presence::Unresolved(error),
    }
}

fn guide_result(
    entry: &Metadata,
    result: io::Result<Metadata>,
    confirmed: io::Result<Metadata>,
) -> Presence<io::Result<bool>> {
    let confirmation = confirmed.and_then(|current| same(entry, &current));
    match (result, confirmation) {
        (Err(error), Ok(())) if !entry.file_type().is_symlink() => Presence::Present(Err(error)),
        (Err(error), _) | (_, Err(error)) => Presence::Unresolved(error),
        (Ok(meta), Ok(())) => Presence::Present(Ok(meta.is_file())),
    }
}

pub(super) fn guide_presence(directory: &Dir, relative: &Path) -> Presence<io::Result<bool>> {
    let entry = match entry_presence(directory, relative) {
        Presence::Present(entry) => entry,
        Presence::ConfirmedAbsent => return Presence::ConfirmedAbsent,
        Presence::Unresolved(error) => return Presence::Unresolved(error),
    };
    // Only an independently observed ordinary entry can carry a known
    // metadata error. A changed entry or failed scope check stays unresolved.
    let result = directory.metadata(relative);
    let confirmed = (|| {
        let current = inspect(directory, relative)?
            .ok_or_else(|| io::Error::other("guide identity could not be confirmed"))?;
        if let Ok(meta) = &result {
            if entry.file_type().is_symlink() {
                same(meta, &directory.metadata(relative)?)?;
            } else {
                same(&entry, meta)?;
            }
        }
        Ok(current)
    })();
    guide_result(&entry, result, confirmed)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> (tempfile::TempDir, Dir) {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir(tmp.path().join("docs")).unwrap();
        std::fs::write(tmp.path().join("docs/guide.md"), b"guide\n").unwrap();
        let dir = Dir::open_ambient_dir(tmp.path(), cap_std::ambient_authority()).unwrap();
        (tmp, dir)
    }
    #[test]
    fn confirmed_entry_and_missing_are_distinct() {
        let (_tmp, dir) = fixture();
        assert!(
            matches!(entry_presence(&dir, Path::new("docs/guide.md")), Presence::Present(meta) if meta.len()==6)
        );
        for name in ["docs/other.md", "new/page.md"] {
            assert!(matches!(
                entry_presence(&dir, Path::new(name)),
                Presence::ConfirmedAbsent
            ));
        }
    }
    #[test]
    fn unconfirmed_is_not_optional_absence() {
        let (_tmp, dir) = fixture();
        let file = Path::new("docs/guide.md");
        let entry = dir.symlink_metadata(file).unwrap();
        assert!(
            matches!(guide_result(&entry, Err(io::ErrorKind::NotFound.into()), Err(io::Error::other("unconfirmed"))), Presence::Unresolved(e) if e.kind()==io::ErrorKind::NotFound)
        );
    }
    #[test]
    fn guide_preserves_confirmed_file_kind() {
        let (_tmp, dir) = fixture();
        for (name, expected) in [("docs/guide.md", true), ("docs", false)] {
            assert!(
                matches!(guide_presence(&dir,Path::new(name)),Presence::Present(Ok(value)) if value==expected)
            );
        }
        assert!(matches!(
            guide_presence(&dir, Path::new("docs/new.md")),
            Presence::ConfirmedAbsent
        ));
    }
    #[test]
    fn first_error_and_original_inputs_remain() {
        let (tmp, dir) = fixture();
        let path = Path::new("docs/guide.md");
        let meta = dir.symlink_metadata(path).unwrap();
        assert!(
            matches!(guide_result(&meta, Err(io::Error::other("observed")),dir.symlink_metadata(path)),Presence::Present(Err(e)) if e.to_string()=="observed")
        );
        assert_eq!(std::fs::read(tmp.path().join(path)).unwrap(), b"guide\n");
    }
}
