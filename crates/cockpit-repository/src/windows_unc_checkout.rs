use crate::legacy_closeout_source::{PinnedRoot, directory_identity, read_regular_cap_bounded};
use crate::{ObserverError, open_cap_directory_nofollow_strict};
use cap_fs_ext::{FollowSymlinks, OpenOptionsFollowExt};
use cap_std::fs::{Dir, Metadata, MetadataExt, OpenOptions};
use cockpit_core::Digest;
use sha2::{Digest as _, Sha256};
use std::{
    ffi::OsStr,
    io::{self, Read, Write},
    os::windows::ffi::OsStrExt,
    path::{Component, Path, Prefix},
};

const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
const MAX_ENTRIES: u64 = 250_000;
const MAX_BYTES: u64 = 32 * 1024 * 1024 * 1024;
const MAX_DEPTH: usize = 128;

#[derive(Debug, PartialEq, Eq)]
pub struct UncCheckoutObservation {
    pub source_identity: [u64; 2],
    pub tree_digest: Digest,
    pub worktree_content_digest: Digest,
    pub revision: String,
}

pub fn observe_unc_checkout(root: &Path) -> Result<UncCheckoutObservation, ObserverError> {
    if !root.is_absolute()
        || !matches!(root.components().next(), Some(Component::Prefix(prefix))
            if matches!(prefix.kind(), Prefix::UNC(..) | Prefix::VerbatimUNC(..)))
    {
        return Err(invalid(root, "expected an absolute UNC checkout"));
    }
    let pinned = PinnedRoot::open(root)?;
    let directory = pinned.directory()?;
    let source_identity = directory_identity(root, &directory)?;
    if source_identity[1] == 0 {
        return Err(invalid(
            root,
            "UNC server did not expose a stable directory identity",
        ));
    }
    let revision = checkout_revision(&directory, root)?;
    let tree_digest = digest_checkout(&directory, root, ScanContents::All)?;
    let worktree_content_digest = digest_checkout(&directory, root, ScanContents::Worktree)?;
    if checkout_revision(&directory, root)? != revision {
        return Err(invalid(
            root,
            "UNC checkout commit changed while being observed",
        ));
    }
    pinned.require_current()?;
    Ok(UncCheckoutObservation {
        source_identity,
        tree_digest,
        worktree_content_digest,
        revision,
    })
}

pub fn observe_local_install_worktree(root: &Path) -> Result<Digest, ObserverError> {
    if !root.is_absolute()
        || !matches!(root.components().next(), Some(Component::Prefix(prefix))
            if matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
    {
        return Err(invalid(root, "expected a separate local install checkout"));
    }
    let pinned = PinnedRoot::open(root)?;
    let digest = digest_checkout(&pinned.directory()?, root, ScanContents::Worktree)?;
    pinned.require_current()?;
    Ok(digest)
}

pub fn copy_unc_install_checkout(
    root: &Path,
    local: &Path,
    expected: &UncCheckoutObservation,
) -> Result<(), ObserverError> {
    let pinned = PinnedRoot::open(root)?;
    let directory = pinned.directory()?;
    if directory_identity(root, &directory)? != expected.source_identity
        || checkout_revision(&directory, root)? != expected.revision
    {
        return Err(invalid(root, "UNC source changed before staging"));
    }
    if !local.is_absolute()
        || !matches!(local.components().next(), Some(Component::Prefix(prefix))
            if matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
    {
        return Err(invalid(local, "expected a separate local install checkout"));
    }
    let destination = PinnedRoot::open(local)?;
    let local_dir = destination.directory()?;
    if directory_identity(local, &local_dir)? == expected.source_identity {
        return Err(invalid(local, "staging destination matches the UNC source"));
    }
    let mut tree = Scan::new(ScanContents::Worktree);
    tree.directory(&directory, root, 0, Some(&local_dir))?;
    if tree.digest(root)? != expected.worktree_content_digest {
        return Err(invalid(root, "UNC worktree changed while staging"));
    }

    let source_git = open_cap_directory_nofollow_strict(&directory, ".git", &root.join(".git"))?;
    let local_git = open_cap_directory_nofollow_strict(&local_dir, ".git", &local.join(".git"))?;
    let objects_path = root.join(".git/objects");
    let source_objects = open_cap_directory_nofollow_strict(&source_git, "objects", &objects_path)?;
    let local_objects =
        open_cap_directory_nofollow_strict(&local_git, "objects", &local.join(".git/objects"))?;
    let info_path = objects_path.join("info");
    if let Some(info) = crate::evidence_store::open_optional_cap_directory_nofollow(
        &source_objects,
        "info",
        &info_path,
    )? {
        for name in ["alternates", "http-alternates"] {
            match info.symlink_metadata(name) {
                Ok(_) => {
                    return Err(invalid(
                        &info_path,
                        "UNC Git object alternates are unsupported",
                    ));
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(read_error(&info_path)(error)),
            }
        }
    }
    Scan::new(ScanContents::Objects).directory(
        &source_objects,
        &objects_path,
        0,
        Some(&local_objects),
    )?;
    let index_path = root.join(".git/index");
    match source_git.symlink_metadata("index") {
        Ok(metadata) if metadata.is_file() => {
            Scan::new(ScanContents::Worktree).file(
                &source_git,
                "index",
                &index_path,
                &metadata,
                Some(&local_git),
            )?;
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(read_error(&index_path)(error)),
        Ok(_) => return Err(invalid(&index_path, "unsupported UNC Git index entry")),
    }
    let head_path = local.join(".git/HEAD");
    let mut options = OpenOptions::new();
    options
        .write(true)
        .truncate(true)
        .follow(FollowSymlinks::No);
    let mut head = local_git
        .open_with("HEAD", &options)
        .map_err(read_error(&head_path))?;
    writeln!(head, "{}", expected.revision).map_err(read_error(&head_path))?;
    destination.require_current()?;
    pinned.require_current()?;
    if observe_unc_checkout(root)? != *expected {
        return Err(invalid(root, "UNC source changed while staging"));
    }
    Ok(())
}

fn checkout_revision(directory: &Dir, root: &Path) -> Result<String, ObserverError> {
    let git_path = root.join(".git");
    let git = open_cap_directory_nofollow_strict(directory, ".git", &git_path)?;
    let head_path = git_path.join("HEAD");
    let head = read_regular_cap_bounded(&git, "HEAD", &head_path, 4096)?;
    let head = std::str::from_utf8(&head).map_err(|_| invalid(&head_path, "invalid Git HEAD"))?;
    let head = head.trim_end_matches(['\r', '\n']);
    if let Some(reference) = head.strip_prefix("ref: ") {
        let branch = reference
            .strip_prefix("refs/heads/")
            .ok_or_else(|| invalid(&head_path, "unsupported Git HEAD reference"))?;
        if !branch.split('/').all(|part| {
            !part.is_empty()
                && !matches!(part, "." | "..")
                && !part.ends_with('.')
                && !part.ends_with(".lock")
                && part
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
        }) {
            return Err(invalid(&head_path, "unsupported Git branch name"));
        }
        let mut named_dir = git.try_clone().map_err(read_error(&git_path))?;
        let mut named_path = git_path.clone();
        let mut parts = reference.rsplitn(2, '/');
        let leaf = parts
            .next()
            .ok_or_else(|| invalid(&head_path, "invalid Git reference"))?;
        let parents = parts
            .next()
            .ok_or_else(|| invalid(&head_path, "invalid Git reference"))?;
        let mut loose = true;
        for part in parents.split('/') {
            named_path.push(part);
            match crate::evidence_store::open_optional_cap_directory_nofollow(
                &named_dir,
                part,
                &named_path,
            )? {
                Some(dir) => named_dir = dir,
                None => {
                    loose = false;
                    break;
                }
            }
        }
        if loose {
            let path = named_path.join(leaf);
            match read_regular_cap_bounded(&named_dir, leaf, &path, 4096) {
                Ok(bytes) => return full_revision(&bytes, &path),
                Err(ObserverError::Read { source, .. })
                    if source.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
        }
        let path = git_path.join("packed-refs");
        let bytes = read_regular_cap_bounded(&git, "packed-refs", &path, 8 * 1024 * 1024)?;
        let text = std::str::from_utf8(&bytes)
            .map_err(|_| invalid(&path, "invalid packed Git references"))?;
        let mut rows = text.lines().filter_map(|line| {
            let (revision, name) = line.split_once(' ')?;
            (name == reference).then_some(revision)
        });
        let revision = rows
            .next()
            .ok_or_else(|| invalid(&path, "Git HEAD reference is missing"))?;
        if rows.next().is_some() {
            return Err(invalid(&path, "Git HEAD reference is ambiguous"));
        }
        full_revision(revision.as_bytes(), &path)
    } else {
        full_revision(head.as_bytes(), &head_path)
    }
}

fn full_revision(bytes: &[u8], path: &Path) -> Result<String, ObserverError> {
    let revision = std::str::from_utf8(bytes).map_err(|_| invalid(path, "invalid Git revision"))?;
    let revision = revision.trim_end_matches(['\r', '\n']);
    if !matches!(revision.len(), 40 | 64)
        || !revision
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return Err(invalid(path, "expected a full Git commit ID"));
    }
    Ok(revision.to_owned())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ScanContents {
    All,
    Worktree,
    Objects,
}

fn digest_checkout(
    directory: &Dir,
    root: &Path,
    contents: ScanContents,
) -> Result<Digest, ObserverError> {
    let mut scan = Scan::new(contents);
    scan.directory(directory, root, 0, None)?;
    scan.digest(root)
}

struct Scan {
    hash: Sha256,
    entries: u64,
    bytes: u64,
    contents: ScanContents,
}

impl Scan {
    fn new(contents: ScanContents) -> Self {
        Self {
            hash: Sha256::new(),
            entries: 0,
            bytes: 0,
            contents,
        }
    }

    fn digest(self, root: &Path) -> Result<Digest, ObserverError> {
        format!("sha256:{}", hex::encode(self.hash.finalize()))
            .parse()
            .map_err(|_| invalid(root, "invalid observation digest"))
    }

    fn directory(
        &mut self,
        dir: &Dir,
        path: &Path,
        depth: usize,
        destination: Option<&Dir>,
    ) -> Result<(), ObserverError> {
        if depth >= MAX_DEPTH {
            return Err(invalid(
                path,
                "UNC checkout exceeds the observation depth limit",
            ));
        }
        let before = dir.dir_metadata().map_err(read_error(path))?;
        if before.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(invalid(
                path,
                "UNC observation directory is a reparse point",
            ));
        }
        let mut names = Vec::new();
        for item in dir.entries().map_err(read_error(path))? {
            self.entries += 1;
            if self.entries > MAX_ENTRIES {
                return Err(invalid(
                    path,
                    "UNC checkout exceeds the observation entry limit",
                ));
            }
            let name = item.map_err(read_error(path))?.file_name();
            if depth == 0
                && self.contents == ScanContents::Worktree
                && name
                    .to_str()
                    .is_some_and(|name| name.eq_ignore_ascii_case(".git"))
            {
                continue;
            }
            if self.contents == ScanContents::Objects && depth == 0 && name == "info" {
                continue;
            }
            names.push(name);
        }
        names.sort_unstable();
        self.hash.update((names.len() as u64).to_le_bytes());
        self.metadata(&before);
        for name in names {
            let child = path.join(&name);
            let name = name
                .to_str()
                .ok_or_else(|| invalid(&child, "UNC checkout name is not Unicode"))?;
            if !matches!(Path::new(name).components().next(), Some(Component::Normal(value))
                if value == OsStr::new(name))
                || name.contains(':')
            {
                return Err(invalid(
                    &child,
                    "UNC checkout name is not a single ordinary path component",
                ));
            }
            if destination.is_some() && name.eq_ignore_ascii_case(".git") {
                return Err(invalid(
                    &child,
                    "nested Git directories require an explicitly prepared checkout",
                ));
            }
            self.name(OsStr::new(name));
            let item = dir.symlink_metadata(name).map_err(read_error(&child))?;
            if item.file_type().is_symlink() {
                if destination.is_some() {
                    return Err(invalid(
                        &child,
                        "UNC checkout links require an explicitly prepared checkout",
                    ));
                }
                self.hash.update(b"L");
                self.metadata(&item);
                let target = dir.read_link_contents(name).map_err(read_error(&child))?;
                self.name(target.as_os_str());
            } else if item.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                return Err(invalid(&child, "unsupported reparse point in UNC checkout"));
            } else if item.is_dir() {
                self.hash.update(b"D");
                let child_dir = open_cap_directory_nofollow_strict(dir, name, &child)?;
                let local_child = destination
                    .map(|local| {
                        match local.create_dir(name) {
                            Ok(()) => {}
                            Err(error)
                                if self.contents == ScanContents::Objects
                                    && depth == 0
                                    && name == "pack"
                                    && error.kind() == io::ErrorKind::AlreadyExists => {}
                            Err(error) => return Err(read_error(&child)(error)),
                        }
                        open_cap_directory_nofollow_strict(local, name, &child)
                    })
                    .transpose()?;
                self.directory(&child_dir, &child, depth + 1, local_child.as_ref())?;
            } else if item.is_file() {
                self.hash.update(b"F");
                self.file(dir, name, &child, &item, destination)?;
            } else {
                return Err(invalid(&child, "unsupported entry in UNC checkout"));
            }
            let current = dir.symlink_metadata(name).map_err(read_error(&child))?;
            if observed_metadata(&item) != observed_metadata(&current) {
                return Err(invalid(
                    &child,
                    "UNC checkout entry changed while being observed",
                ));
            }
        }
        let after = dir.dir_metadata().map_err(read_error(path))?;
        if observed_metadata(&before) != observed_metadata(&after) {
            return Err(invalid(
                path,
                "UNC checkout directory changed while being observed",
            ));
        }
        Ok(())
    }

    fn file(
        &mut self,
        dir: &Dir,
        name: &str,
        path: &Path,
        enumerated: &Metadata,
        destination: Option<&Dir>,
    ) -> Result<(), ObserverError> {
        let mut options = OpenOptions::new();
        options.read(true).follow(FollowSymlinks::No);
        let mut file = dir.open_with(name, &options).map_err(read_error(path))?;
        let before = file.metadata().map_err(read_error(path))?;
        if !before.is_file() || before.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(invalid(path, "UNC checkout file is not a regular entry"));
        }
        if observed_metadata(enumerated) != observed_metadata(&before) {
            return Err(invalid(
                path,
                "UNC checkout file changed before it was opened",
            ));
        }
        self.metadata(&before);
        self.hash.update(before.len().to_le_bytes());
        let mut output = destination
            .map(|local| {
                let mut options = OpenOptions::new();
                options
                    .write(true)
                    .create_new(true)
                    .follow(FollowSymlinks::No);
                local.open_with(name, &options).map_err(read_error(path))
            })
            .transpose()?;
        let mut buffer = [0; 64 * 1024];
        let mut bytes = 0;
        loop {
            let length = file.read(&mut buffer).map_err(read_error(path))?;
            if length == 0 {
                break;
            }
            self.bytes += length as u64;
            bytes += length as u64;
            if self.bytes > MAX_BYTES || bytes > before.len() {
                return Err(invalid(
                    path,
                    "UNC checkout exceeds the observation byte limit or changed while being observed",
                ));
            }
            if let Some(output) = &mut output {
                output
                    .write_all(&buffer[..length])
                    .map_err(read_error(path))?;
            }
            self.hash.update(&buffer[..length]);
        }
        let after = file.metadata().map_err(read_error(path))?;
        if bytes != before.len() || observed_metadata(&before) != observed_metadata(&after) {
            return Err(invalid(
                path,
                "UNC checkout file changed while being observed",
            ));
        }
        Ok(())
    }

    fn name(&mut self, name: &OsStr) {
        self.hash
            .update((name.encode_wide().count() as u64).to_le_bytes());
        for unit in name.encode_wide() {
            self.hash.update(unit.to_le_bytes());
        }
    }

    fn metadata(&mut self, metadata: &Metadata) {
        if self.contents == ScanContents::Worktree {
            return;
        }
        let (kind, length, created, modified) = observed_metadata(metadata);
        self.hash.update(kind.to_le_bytes());
        self.hash.update(length.to_le_bytes());
        self.hash.update(created.to_le_bytes());
        self.hash.update(modified.to_le_bytes());
    }
}

fn observed_metadata(metadata: &Metadata) -> (u32, u64, u64, u64) {
    (
        metadata.file_attributes(),
        metadata.len(),
        metadata.creation_time(),
        metadata.last_write_time(),
    )
}

fn read_error(path: &Path) -> impl FnOnce(io::Error) -> ObserverError + '_ {
    move |source| ObserverError::Read {
        path: path.to_path_buf(),
        source,
    }
}

fn invalid(path: &Path, message: &str) -> ObserverError {
    ObserverError::State {
        path: path.to_path_buf(),
        message: message.into(),
    }
}
