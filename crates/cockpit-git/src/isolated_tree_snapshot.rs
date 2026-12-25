use super::{
    GitError, IsolatedStagedTree, MAX_EXACT_BLOB_BATCH_BYTES, MAX_EXACT_BLOB_BATCH_OBJECTS,
    MAX_EXACT_BLOB_BYTES, bounded_process_output_with_input_file,
    exact_blob_batch::read_exact_blobs_with_command,
    isolated_staged_tree::{private_git, private_git_command},
    valid_commit_oid, validate_literal_repo_path,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, OpenOptions},
    io::{Seek, Write},
    path::Path,
    time::{Duration, Instant},
};

const MAX_PATHS: usize = 4096;
const MAX_CONTENT_BYTES: usize = 64 * 1024 * 1024;
const TIME_LIMIT: Duration = Duration::from_secs(60);

pub struct IsolatedExecutionSnapshot {
    root: tempfile::TempDir,
    tree_oid: String,
}

impl IsolatedExecutionSnapshot {
    pub fn root(&self) -> &Path {
        self.root.path()
    }

    pub fn tree_oid(&self) -> &str {
        &self.tree_oid
    }
}

struct TreeEntry<'a> {
    executable: bool,
    oid: &'a str,
    size: usize,
    path: &'a str,
}

impl IsolatedStagedTree {
    pub(super) fn verify_exact_execution_snapshot(
        &self,
        snapshot: &IsolatedExecutionSnapshot,
    ) -> Result<(), GitError> {
        if snapshot.tree_oid() != self.tree_oid() {
            return Err(snapshot_unverified());
        }
        let listing = private_git(
            self.object_store(),
            &["ls-tree", "--full-tree", "-r", "-l", "-z", self.tree_oid()],
        )?;
        let entries = parse_entries(&listing.stdout, self.tree_oid().len())?;
        verify_snapshot(
            self.object_store(),
            snapshot.root(),
            &entries,
            None,
            TIME_LIMIT,
        )
    }

    pub fn materialize_execution_snapshot(&self) -> Result<IsolatedExecutionSnapshot, GitError> {
        let started = Instant::now();
        let remaining = || {
            TIME_LIMIT
                .checked_sub(started.elapsed())
                .filter(|d| !d.is_zero())
                .ok_or_else(snapshot_unverified)
        };
        let store = self.object_store();
        let listing = private_git(
            store,
            &["ls-tree", "--full-tree", "-r", "-l", "-z", self.tree_oid()],
        )?;
        let entries = parse_entries(&listing.stdout, self.tree_oid().len())?;
        let root = tempfile::tempdir().map_err(|_| snapshot_unverified())?;
        let mut cursor = entries.as_slice();
        while !cursor.is_empty() {
            let mut bytes = 0;
            let count = cursor
                .iter()
                .take(MAX_EXACT_BLOB_BATCH_OBJECTS)
                .take_while(|item| {
                    bytes += item.size;
                    bytes <= MAX_EXACT_BLOB_BATCH_BYTES
                })
                .count();
            let (group, rest) = cursor.split_at(count);
            if group.is_empty() {
                return Err(snapshot_unverified());
            }
            let expected: Vec<_> = group.iter().map(|entry| (entry.oid, entry.size)).collect();
            let command = private_git_command(store, &["cat-file", "--batch"]);
            let blobs = read_exact_blobs_with_command(command, &expected, remaining()?)?;
            for (entry, blob) in group.iter().zip(blobs) {
                let destination = root.path().join(entry.path);
                fs::create_dir_all(destination.parent().ok_or_else(snapshot_unverified)?)
                    .map_err(|_| snapshot_unverified())?;
                let mut output = OpenOptions::new()
                    .create_new(true)
                    .write(true)
                    .open(destination)
                    .map_err(|_| snapshot_unverified())?;
                output.write_all(&blob).map_err(|_| snapshot_unverified())?;
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let mode = if entry.executable { 0o700 } else { 0o600 };
                    output
                        .set_permissions(fs::Permissions::from_mode(mode))
                        .map_err(|_| snapshot_unverified())?;
                }
            }
            cursor = rest;
        }
        verify_snapshot(store, root.path(), &entries, None, remaining()?)?;
        Ok(IsolatedExecutionSnapshot {
            root,
            tree_oid: self.tree_oid().to_owned(),
        })
    }
}

fn parse_entries(bytes: &[u8], oid_len: usize) -> Result<Vec<TreeEntry<'_>>, GitError> {
    let bytes = bytes.strip_suffix(&[0]).ok_or_else(snapshot_unverified)?;
    let mut entries = Vec::new();
    let mut total = 0usize;
    let mut identities = BTreeMap::new();
    let mut files = BTreeSet::new();
    for row in bytes.split(|byte| *byte == 0) {
        let row = std::str::from_utf8(row).map_err(|_| snapshot_unverified())?;
        let (header, path) = row.split_once('\t').ok_or_else(snapshot_unverified)?;
        let fields: Vec<_> = header.split_ascii_whitespace().collect();
        let [mode, "blob", oid, size] = fields.as_slice() else {
            return Err(snapshot_unverified());
        };
        let size = size.parse::<usize>().map_err(|_| snapshot_unverified())?;
        total = total.checked_add(size).ok_or_else(snapshot_unverified)?;
        if !matches!(*mode, "100644" | "100755")
            || oid.len() != oid_len
            || !valid_commit_oid(oid)
            || size > MAX_EXACT_BLOB_BYTES
            || total > MAX_CONTENT_BYTES
            || entries.len() == MAX_PATHS
        {
            return Err(snapshot_unverified());
        }
        validate_literal_repo_path(path)?;
        let mut prefix = path;
        loop {
            let component = prefix.rsplit('/').next().ok_or_else(snapshot_unverified)?;
            if !portable_component(component)
                || identities
                    .insert(prefix.to_lowercase(), prefix)
                    .is_some_and(|known| known != prefix)
            {
                return Err(snapshot_unverified());
            }
            let Some((parent, _)) = prefix.rsplit_once('/') else {
                break;
            };
            prefix = parent;
        }
        if !files.insert(path) {
            return Err(snapshot_unverified());
        }
        entries.push(TreeEntry {
            executable: *mode == "100755",
            size,
            oid,
            path,
        });
    }
    Ok(entries)
}

fn portable_component(component: &str) -> bool {
    let stem = component
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_uppercase();
    !component.eq_ignore_ascii_case(".git")
        && !component.ends_with(['.', ' '])
        && !component
            .chars()
            .any(|ch| ch.is_control() || matches!(ch, '"' | ':' | '<' | '>' | '?' | '*' | '|'))
        && !matches!(
            stem.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        )
        && !["COM", "LPT"].iter().any(|prefix| {
            stem.strip_prefix(prefix).is_some_and(|suffix| {
                matches!(
                    suffix,
                    "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                )
            })
        })
}

pub(super) fn verify_private_execution_checkout(
    worktree: &Path,
    tree_oid: &str,
) -> Result<(), GitError> {
    let store = worktree.join(".git");
    if !fs::symlink_metadata(&store).is_ok_and(|metadata| metadata.file_type().is_dir())
        || !matches!(fs::symlink_metadata(store.join("objects/info/alternates")), Err(error) if error.kind() == std::io::ErrorKind::NotFound)
        || !matches!(fs::symlink_metadata(store.join("shallow")), Err(error) if error.kind() == std::io::ErrorKind::NotFound)
    {
        return Err(snapshot_unverified());
    }
    let listing = private_git(
        &store,
        &["ls-tree", "--full-tree", "-r", "-l", "-z", tree_oid],
    )?;
    let entries = parse_entries(&listing.stdout, tree_oid.len())?;
    verify_snapshot(&store, worktree, &entries, Some(&store), TIME_LIMIT)
}

fn verify_snapshot(
    store: &Path,
    root: &Path,
    entries: &[TreeEntry<'_>],
    git_metadata: Option<&Path>,
    timeout: Duration,
) -> Result<(), GitError> {
    let expected_paths: BTreeSet<_> = entries.iter().map(|entry| Path::new(entry.path)).collect();
    let mut observed_paths = BTreeSet::new();
    let mut directories = vec![root.to_owned()];
    let started = Instant::now();
    let mut visits = 0usize;
    while let Some(directory) = directories.pop() {
        for child in fs::read_dir(&directory).map_err(|_| snapshot_unverified())? {
            let child = child.map_err(|_| snapshot_unverified())?;
            let path = child.path();
            visits += 1;
            if visits > MAX_PATHS * 16 || started.elapsed() >= timeout {
                return Err(snapshot_unverified());
            }
            let kind = child.file_type().map_err(|_| snapshot_unverified())?;
            if git_metadata == Some(path.as_path()) && kind.is_dir() {
                continue;
            }
            if kind.is_dir() {
                directories.push(path);
            } else if kind.is_file() {
                let relative = path.strip_prefix(root).map_err(|_| snapshot_unverified())?;
                if !expected_paths.contains(relative) || !observed_paths.insert(relative.to_owned())
                {
                    return Err(snapshot_unverified());
                }
            } else {
                return Err(snapshot_unverified());
            }
        }
    }
    let mut input = tempfile::tempfile().map_err(|_| snapshot_unverified())?;
    for entry in entries {
        let file =
            fs::symlink_metadata(root.join(entry.path)).map_err(|_| snapshot_unverified())?;
        if !file.file_type().is_file() || file.len() != entry.size as u64 {
            return Err(snapshot_unverified());
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if (file.permissions().mode() & 0o100 != 0) != entry.executable {
                return Err(snapshot_unverified());
            }
        }
        #[cfg(not(unix))]
        let _ = entry.executable;
        writeln!(&mut input, "{}", entry.path).map_err(|_| snapshot_unverified())?;
    }
    input.rewind().map_err(|_| snapshot_unverified())?;
    let mut command = private_git_command(store, &["hash-object", "--no-filters", "--stdin-paths"]);
    #[cfg(windows)]
    let store_identity = store.canonicalize().map_err(|_| snapshot_unverified())?;
    #[cfg(windows)]
    let store_operand = crate::local_transport::canonical_windows_git_operand(&store_identity)
        .ok_or_else(snapshot_unverified)?;
    #[cfg(windows)]
    command
        .current_dir(root)
        .env("GIT_DIR", store_operand.as_ref());
    #[cfg(not(windows))]
    command.current_dir(root).env("GIT_DIR", store);
    let remaining = timeout
        .checked_sub(started.elapsed())
        .filter(|left| !left.is_zero())
        .ok_or_else(snapshot_unverified)?;
    let result = bounded_process_output_with_input_file(command, input, MAX_PATHS * 65, remaining)?;
    let actual = std::str::from_utf8(&result.stdout).map_err(|_| snapshot_unverified())?;
    if !exact_snapshot_observed!(
        typed,
        &observed_paths,
        &expected_paths,
        result.success.then_some(actual),
        entries,
        ordered_paths_equal,
        ordered_hashes_equal
    ) {
        return Err(snapshot_unverified());
    }
    Ok(())
}

fn ordered_paths_equal(
    observed: &BTreeSet<std::path::PathBuf>,
    expected: &BTreeSet<&Path>,
) -> bool {
    observed
        .iter()
        .map(|path| path.as_path())
        .eq(expected.iter().copied())
}

fn ordered_hashes_equal(actual: &str, entries: &[TreeEntry<'_>]) -> bool {
    actual.lines().eq(entries.iter().map(|entry| entry.oid))
}

mod selection_rule;
use selection_rule::exact_snapshot_observed;

fn snapshot_unverified() -> GitError {
    GitError::Command("exact isolated execution snapshot unavailable".into())
}
