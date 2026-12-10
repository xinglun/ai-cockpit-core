use super::{Command, ObserverError, Path, PathBuf, fs, git_text, valid_git_object_id};

pub(super) fn canonical_path(path: &Path) -> Result<PathBuf, ObserverError> {
    fs::canonicalize(path).map_err(|source| ObserverError::Read {
        path: path.to_path_buf(),
        source,
    })
}

pub(super) fn canonical_expected_path(path: &str) -> Result<PathBuf, ObserverError> {
    let path = Path::new(path);
    path.canonicalize()
        .or_else(|_| {
            if path.is_absolute() {
                Ok(path.to_path_buf())
            } else {
                Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "expected path must be absolute",
                ))
            }
        })
        .map_err(|source| ObserverError::Read {
            path: path.to_path_buf(),
            source,
        })
}

pub(super) fn worktree_paths_identical(left: &Path, right: &Path) -> bool {
    match (left.canonicalize(), right.canonicalize()) {
        (Ok(left), Ok(right)) => left == right,
        _ => left == right,
    }
}

pub(super) fn git_dir_paths_identical(left: &Path, right: &Path) -> bool {
    match (left.canonicalize(), right.canonicalize()) {
        (Ok(left), Ok(right)) => left == right,
        _ => left == right,
    }
}

pub(super) fn worktree_git_dir_reference(worktree: &Path) -> Option<PathBuf> {
    let git_file = worktree.join(".git");
    let metadata = fs::symlink_metadata(&git_file).ok()?;
    let value = if metadata.file_type().is_symlink() {
        fs::read_link(&git_file).ok()?
    } else if metadata.is_file() {
        let contents = crate::read_governance_text(&git_file).ok()?;
        let target = contents.trim().strip_prefix("gitdir: ")?;
        PathBuf::from(target)
    } else {
        return None;
    };
    if value.is_absolute() {
        Some(value)
    } else {
        Some(worktree.join(value))
    }
}

pub(super) fn git_common_dir(root: &Path) -> Result<PathBuf, ObserverError> {
    let reported = git_text(
        root,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    )
    .ok_or_else(|| ObserverError::State {
        path: root.to_path_buf(),
        message: "cannot determine Git common directory".into(),
    })?;
    canonical_path(Path::new(&reported))
}

pub(super) fn post_merge_sync_error(root: &Path, message: impl Into<String>) -> ObserverError {
    ObserverError::State {
        path: root.join(".ai/decisions"),
        message: message.into(),
    }
}

pub(super) fn commit_tree_and_parents(
    root: &Path,
    revision: &str,
) -> Result<(String, Vec<String>), ObserverError> {
    let output = git_text(root, &["show", "-s", "--format=%T %P", revision]).ok_or_else(|| {
        post_merge_sync_error(
            root,
            format!("post-merge sync commit is unavailable: {revision}"),
        )
    })?;
    let mut fields = output.split_whitespace();
    let tree = fields.next().unwrap_or_default().to_owned();
    let parents = fields.map(str::to_owned).collect::<Vec<_>>();
    if !valid_git_object_id(&tree) || parents.iter().any(|parent| !valid_git_object_id(parent)) {
        return Err(post_merge_sync_error(
            root,
            format!("post-merge sync commit metadata is invalid: {revision}"),
        ));
    }
    Ok((tree, parents))
}

pub(super) fn is_ancestor(
    root: &Path,
    ancestor: &str,
    descendant: &str,
) -> Result<bool, ObserverError> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["merge-base", "--is-ancestor", ancestor, descendant])
        .output()
        .map_err(|source| ObserverError::Read {
            path: root.to_path_buf(),
            source,
        })?;
    match output.status.code() {
        Some(0) => Ok(true),
        Some(1) => Ok(false),
        _ => Err(post_merge_sync_error(
            root,
            format!("cannot determine commit ancestry: {ancestor} -> {descendant}"),
        )),
    }
}

pub(super) fn require_exact_parent_chain(
    root: &Path,
    revision: &str,
    expected_parents: &[&str],
) -> Result<(), ObserverError> {
    let (_, actual_parents) = commit_tree_and_parents(root, revision)?;
    if actual_parents
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        != expected_parents
    {
        return Err(post_merge_sync_error(
            root,
            format!("unexpected parent list for post-merge sync commit {revision}"),
        ));
    }
    Ok(())
}

pub(super) fn git_blob_bytes(
    root: &Path,
    revision: &str,
    path: &str,
) -> Result<Vec<u8>, ObserverError> {
    let spec = format!("{revision}:{path}");
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["show", &spec])
        .output()
        .map_err(|source| ObserverError::Read {
            path: root.to_path_buf(),
            source,
        })?;
    if !output.status.success() {
        return Err(post_merge_sync_error(
            root,
            format!(
                "required committed blob could not be read: {spec}; Git status={}; stderr={}",
                output.status,
                String::from_utf8_lossy(&output.stderr).trim()
            ),
        ));
    }
    Ok(output.stdout)
}

pub(super) fn git_json(
    root: &Path,
    revision: &str,
    path: &str,
) -> Result<serde_json::Value, ObserverError> {
    let bytes = git_blob_bytes(root, revision, path)?;
    crate::reject_duplicate_json_keys(&bytes).map_err(|error| {
        post_merge_sync_error(
            root,
            format!("committed JSON has duplicate keys at {path}: {error}"),
        )
    })?;
    serde_json::from_slice(&bytes).map_err(|error| {
        post_merge_sync_error(
            root,
            format!("committed JSON is invalid at {path}: {error}"),
        )
    })
}

pub(super) struct HistoricalGitCheckout {
    _directory: tempfile::TempDir,
    pub(super) repository: PathBuf,
}

pub(super) fn historical_clone_location(
    source: &Path,
) -> Result<(PathBuf, PathBuf), ObserverError> {
    let cwd = source.to_path_buf();
    #[cfg(windows)]
    let cwd = if cwd.as_os_str().len() > 200 {
        existing_windows_short_clone_source(source)?
    } else {
        cwd
    };
    let argument = PathBuf::from(".");
    let resolved = fs::canonicalize(cwd.join(&argument)).map_err(|source| ObserverError::Read {
        path: cwd.join(&argument),
        source,
    })?;
    if resolved != source {
        return Err(post_merge_sync_error(
            source,
            "local clone source identity changed",
        ));
    }
    Ok((cwd, argument))
}

#[cfg(windows)]
fn existing_windows_short_clone_source(source: &Path) -> Result<PathBuf, ObserverError> {
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use windows_sys::Win32::Storage::FileSystem::GetShortPathNameW;
    let input: Vec<u16> = source.as_os_str().encode_wide().chain(Some(0)).collect();
    let required = unsafe { GetShortPathNameW(input.as_ptr(), std::ptr::null_mut(), 0) };
    if required == 0 {
        return Err(ObserverError::Read {
            path: source.to_path_buf(),
            source: std::io::Error::last_os_error(),
        });
    }
    if required > 32768 {
        return Err(post_merge_sync_error(
            source,
            "invalid Windows short-name buffer size",
        ));
    }
    let mut output = vec![0u16; required as usize];
    let written = unsafe { GetShortPathNameW(input.as_ptr(), output.as_mut_ptr(), required) };
    if written == 0 {
        return Err(ObserverError::Read {
            path: source.to_path_buf(),
            source: std::io::Error::last_os_error(),
        });
    }
    if written >= required {
        return Err(post_merge_sync_error(
            source,
            "Windows short-name source changed during lookup",
        ));
    }
    let alias = PathBuf::from(std::ffi::OsString::from_wide(&output[..written as usize]));
    if alias.as_os_str().len() > 200 {
        return Err(post_merge_sync_error(
            source,
            "no existing short source name fits the Windows Git bootstrap limit",
        ));
    }
    Ok(alias)
}

pub(super) fn materialize_git_revision(
    root: &Path,
    revision: &str,
) -> Result<HistoricalGitCheckout, ObserverError> {
    let source = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.to_path_buf(),
        source,
    })?;
    #[cfg(windows)]
    let use_bundle = source.as_os_str().len() > 200;
    #[cfg(not(windows))]
    let use_bundle = false;
    let (clone_cwd, clone_source) = if use_bundle {
        (source.to_path_buf(), PathBuf::new())
    } else {
        historical_clone_location(&source)?
    };
    let temp_root = std::env::temp_dir();
    let directory = tempfile::Builder::new()
        .prefix("cockpit-finalization-history-")
        .tempdir_in(&temp_root)
        .map_err(|source| ObserverError::Read {
            path: temp_root,
            source,
        })?;
    #[cfg(windows)]
    let (clone_cwd, clone_source) = if use_bundle {
        prepare_windows_source_bundle(&source, revision, directory.path())?
    } else {
        (clone_cwd, clone_source)
    };
    let mut checkout = HistoricalGitCheckout {
        repository: directory.path().join("repository"),
        _directory: directory,
    };
    let mut clone_command = Command::new("git");
    clone_command
        .current_dir(&clone_cwd)
        .args(["-c", "core.longpaths=true", "clone", "--quiet"]);
    if !use_bundle {
        clone_command.args(["--shared", "--local"]);
    }
    let clone = clone_command
        .args([
            "--no-checkout",
            "--config",
            "core.autocrlf=false",
            "--config",
            "core.longpaths=true",
        ])
        .arg("--")
        .arg(&clone_source)
        .arg(&checkout.repository)
        .output()
        .map_err(|source| ObserverError::Read {
            path: checkout.repository.clone(),
            source,
        })?;
    if !clone.status.success() {
        return Err(post_merge_sync_error(
            root,
            format!(
                "cannot create an isolated historical checkout: {}",
                String::from_utf8_lossy(&clone.stderr).trim()
            ),
        ));
    }
    let detached = Command::new("git")
        .arg("-C")
        .arg(&checkout.repository)
        .args(["checkout", "--quiet", "--detach"])
        .arg(revision)
        .output()
        .map_err(|source| ObserverError::Read {
            path: checkout.repository.clone(),
            source,
        })?;
    if !detached.status.success() {
        return Err(post_merge_sync_error(
            root,
            format!(
                "cannot materialize archive-stage revision {revision}: {}",
                String::from_utf8_lossy(&detached.stderr).trim()
            ),
        ));
    }
    checkout.repository =
        fs::canonicalize(&checkout.repository).map_err(|source| ObserverError::Read {
            path: checkout.repository.clone(),
            source,
        })?;
    #[cfg(windows)]
    if use_bundle {
        verify_windows_bundle_checkout(&source, revision, &checkout.repository)?;
    }
    Ok(checkout)
}

#[cfg(windows)]
fn windows_dos_metadata_locator(source: &Path) -> Result<PathBuf, ObserverError> {
    use std::os::windows::{
        ffi::{OsStrExt, OsStringExt},
        fs::MetadataExt,
    };
    for entry in [
        source.join(".git"),
        source.join(".git/HEAD"),
        source.join(".git/objects"),
    ] {
        let metadata = fs::symlink_metadata(&entry).map_err(|source| ObserverError::Read {
            path: entry.clone(),
            source,
        })?;
        if metadata.file_type().is_symlink() || metadata.file_attributes() & 0x400 != 0 {
            return Err(post_merge_sync_error(
                source,
                "Windows bundle source metadata is a reparse point",
            ));
        }
    }
    if !source.join(".git").is_dir() {
        return Err(post_merge_sync_error(
            source,
            "Windows long-source bundle requires an ordinary Git directory",
        ));
    }
    let alias = existing_windows_short_clone_source(source)?.join(".git");
    let mut units: Vec<u16> = alias.as_os_str().encode_wide().collect();
    if units.starts_with(&[92, 92, 63, 92]) && units.get(5) == Some(&58) {
        units.drain(..4);
    }
    for unit in &mut units {
        if *unit == 92 {
            *unit = 47;
        }
    }
    let locator = PathBuf::from(std::ffi::OsString::from_wide(&units));
    let canonical = fs::canonicalize(&locator).map_err(|source| ObserverError::Read {
        path: locator.clone(),
        source,
    })?;
    if canonical != source.join(".git") {
        return Err(post_merge_sync_error(
            source,
            "Windows bundle metadata source identity changed",
        ));
    }
    Ok(locator)
}

#[cfg(windows)]
pub(super) fn windows_metadata_output(
    source: &Path,
    args: &[&std::ffi::OsStr],
) -> Result<Vec<u8>, ObserverError> {
    let cwd = source
        .ancestors()
        .find(|path| path.as_os_str().len() <= 200)
        .ok_or_else(|| post_merge_sync_error(source, "no short physical metadata cwd"))?;
    let locator = windows_dos_metadata_locator(source)?;
    let output = Command::new("git")
        .current_dir(cwd)
        .args(["-c", "core.longpaths=true", "--git-dir"])
        .arg(locator)
        .args(args)
        .output()
        .map_err(|source| ObserverError::Read {
            path: cwd.to_path_buf(),
            source,
        })?;
    if !output.status.success() {
        return Err(post_merge_sync_error(
            source,
            format!(
                "Windows metadata transport failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ),
        ));
    }
    Ok(output.stdout)
}

#[cfg(windows)]
fn prepare_windows_source_bundle(
    source: &Path,
    revision: &str,
    directory: &Path,
) -> Result<(PathBuf, PathBuf), ObserverError> {
    use std::ffi::OsStr;
    let bundle = directory.join("source.bundle");
    windows_metadata_output(
        source,
        &[
            OsStr::new("bundle"),
            OsStr::new("create"),
            bundle.as_os_str(),
            OsStr::new("--all"),
            OsStr::new(revision),
        ],
    )?;
    let cwd = source
        .ancestors()
        .find(|path| path.as_os_str().len() <= 200)
        .ok_or_else(|| post_merge_sync_error(source, "no short physical bundle cwd"))?;
    Ok((cwd.to_path_buf(), bundle))
}

#[cfg(windows)]
fn verify_windows_bundle_checkout(
    source: &Path,
    revision: &str,
    checkout: &Path,
) -> Result<(), ObserverError> {
    use std::ffi::OsStr;
    let requested_tree = format!("{revision}^{{tree}}");
    let expected_tree = windows_metadata_output(
        source,
        &[
            OsStr::new("rev-parse"),
            OsStr::new("--verify"),
            OsStr::new(&requested_tree),
        ],
    )?;
    let output = Command::new("git")
        .arg("-C")
        .arg(checkout)
        .args(["rev-parse", "HEAD", "HEAD^{tree}"])
        .output()
        .map_err(|source| ObserverError::Read {
            path: checkout.to_path_buf(),
            source,
        })?;
    let actual = String::from_utf8_lossy(&output.stdout);
    let mut lines = actual.lines();
    if !output.status.success()
        || lines.next() != Some(revision)
        || lines.next() != Some(String::from_utf8_lossy(&expected_tree).trim())
    {
        return Err(post_merge_sync_error(
            source,
            "Windows bundle checkout HEAD/tree identity mismatch",
        ));
    }
    Ok(())
}
