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

pub(super) fn materialize_git_revision(
    root: &Path,
    revision: &str,
) -> Result<HistoricalGitCheckout, ObserverError> {
    let source = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.to_path_buf(),
        source,
    })?;
    #[cfg(any(windows, test))]
    let use_transport = source.as_os_str().len() > 200;
    #[cfg(not(any(windows, test)))]
    let use_transport = false;
    let (clone_cwd, clone_source) = if use_transport {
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
    #[cfg(any(windows, test))]
    let source_transport = if use_transport {
        Some(prepare_windows_source_transport(
            &source,
            revision,
            directory.path(),
        )?)
    } else {
        None
    };
    #[cfg(any(windows, test))]
    let (clone_cwd, clone_source) = match &source_transport {
        Some((transport, _)) => (directory.path().to_path_buf(), transport.clone()),
        None => (clone_cwd, clone_source),
    };
    let mut checkout = HistoricalGitCheckout {
        repository: directory.path().join("repository"),
        _directory: directory,
    };
    let mut clone_command = Command::new("git");
    clone_command
        .current_dir(&clone_cwd)
        .args(["-c", "core.longpaths=true", "clone", "--quiet"]);
    clone_command.arg("--local");
    if !use_transport {
        clone_command.arg("--shared");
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
    #[cfg(any(windows, test))]
    if let Some((_, expected_tree)) = source_transport {
        verify_windows_transport_checkout(&source, revision, &expected_tree, &checkout.repository)?;
    }
    Ok(checkout)
}

#[cfg(any(windows, test))]
fn check_transport_source(source: &Path) -> Result<(), ObserverError> {
    #[cfg(windows)]
    use std::os::windows::fs::MetadataExt;
    for entry in [
        source.join(".git"),
        source.join(".git/HEAD"),
        source.join(".git/objects"),
    ] {
        let metadata = fs::symlink_metadata(&entry).map_err(|source| ObserverError::Read {
            path: entry.clone(),
            source,
        })?;
        let special = metadata.file_type().is_symlink();
        #[cfg(windows)]
        let special = special || metadata.file_attributes() & 0x400 != 0;
        if special {
            return Err(post_merge_sync_error(
                source,
                "Windows transport source metadata is a reparse point",
            ));
        }
    }
    if !source.join(".git").is_dir() {
        return Err(post_merge_sync_error(
            source,
            "Windows long-source transport requires an ordinary Git directory",
        ));
    }
    Ok(())
}

#[cfg(any(windows, test))]
fn historical_transport_git(directory: &Path) -> Command {
    let mut command = Command::new("git");
    command
        .current_dir(directory)
        .args(["--no-replace-objects", "-c", "core.longpaths=true"])
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_COMMON_DIR")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("GIT_OBJECT_DIRECTORY")
        .env_remove("GIT_ALTERNATE_OBJECT_DIRECTORIES");
    command
}

#[cfg(any(windows, test))]
fn exact_object_export_command(source: &Path, transport: &Path) -> Result<Command, ObserverError> {
    let object_dir = source.join(".git/objects");
    #[cfg(windows)]
    let operand = cockpit_git::canonical_windows_git_operand(&object_dir).ok_or_else(|| {
        post_merge_sync_error(source, "cannot bind the exact Windows Git object directory")
    })?;
    #[cfg(windows)]
    let operand: &str = operand.as_ref();
    #[cfg(not(windows))]
    let operand = object_dir.to_str().ok_or_else(|| {
        post_merge_sync_error(
            source,
            "cannot encode the exact Git alternate object directory",
        )
    })?;
    let mut alternate = String::with_capacity(operand.len() + 2);
    alternate.push('"');
    for ch in operand.chars() {
        if matches!(ch, '"' | '\\') {
            alternate.push('\\');
        }
        alternate.push(ch);
    }
    alternate.push('"');
    let mut export = historical_transport_git(transport);
    export
        .args(["pack-objects", "--revs", "--stdout"])
        .env("GIT_ALTERNATE_OBJECT_DIRECTORIES", alternate)
        .env("GIT_NO_LAZY_FETCH", "1");
    Ok(export)
}

#[cfg(any(windows, test))]
fn windows_transport_output(
    source: &Path,
    phase: &str,
    mut command: Command,
) -> Result<Vec<u8>, ObserverError> {
    let output = command
        .output()
        .map_err(|source_error| ObserverError::Read {
            path: source.to_path_buf(),
            source: source_error,
        })?;
    if !output.status.success() {
        return Err(post_merge_sync_error(
            source,
            format!(
                "Windows historical transport {phase} failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ),
        ));
    }
    Ok(output.stdout)
}

#[cfg(any(windows, test))]
fn prepare_windows_source_transport(
    source: &Path,
    revision: &str,
    directory: &Path,
) -> Result<(PathBuf, String), ObserverError> {
    if !valid_git_object_id(revision) {
        return Err(post_merge_sync_error(
            source,
            "historical source revision must be an exact object ID",
        ));
    }
    check_transport_source(source)?;
    let format = if revision.len() == 64 {
        "sha256"
    } else {
        "sha1"
    };
    const SOURCE_REF: &str = "refs/heads/cockpit-historical-source";
    let transport = directory.join("source.git");
    let mut init = historical_transport_git(directory);
    init.args(["init", "--bare", "--template=", "--object-format", format])
        .arg(&transport);
    windows_transport_output(source, "init", init)?;
    let io = |source_error| ObserverError::Read {
        path: source.to_path_buf(),
        source: source_error,
    };
    use std::io::{Seek, Write};
    let mut input = tempfile::tempfile_in(directory).map_err(io)?;
    writeln!(input, "{revision}").map_err(io)?;
    input.rewind().map_err(io)?;
    let mut object_pack = tempfile::tempfile_in(directory).map_err(io)?;
    let mut export = exact_object_export_command(source, &transport)?;
    export
        .stdin(input)
        .stdout(object_pack.try_clone().map_err(io)?);
    windows_transport_output(source, "export exact objects", export)?;
    object_pack.rewind().map_err(io)?;
    let mut import = historical_transport_git(&transport);
    import.args(["index-pack", "--stdin"]).stdin(object_pack);
    windows_transport_output(source, "import exact objects", import)?;
    let mut bind = historical_transport_git(&transport);
    bind.args(["update-ref", SOURCE_REF, revision]);
    windows_transport_output(source, "bind exact revision", bind)?;
    let mut tree = historical_transport_git(&transport);
    tree.args(["rev-parse", "--verify", &format!("{SOURCE_REF}^{{tree}}")]);
    let tree = windows_transport_output(source, "read exact tree", tree)?;
    let tree = String::from_utf8_lossy(&tree).trim().to_owned();
    if !valid_git_object_id(&tree) || tree.len() != revision.len() {
        return Err(post_merge_sync_error(
            source,
            "historical source tree identity is invalid",
        ));
    }
    let mut head = historical_transport_git(&transport);
    head.args(["symbolic-ref", "HEAD", SOURCE_REF]);
    windows_transport_output(source, "bind temporary HEAD", head)?;
    Ok((PathBuf::from("source.git"), tree))
}

#[cfg(any(windows, test))]
fn verify_windows_transport_checkout(
    source: &Path,
    revision: &str,
    expected_tree: &str,
    checkout: &Path,
) -> Result<(), ObserverError> {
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
        || lines.next() != Some(expected_tree)
    {
        return Err(post_merge_sync_error(
            source,
            "Windows transport checkout HEAD/tree identity mismatch",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod windows_transport_spawn_tests {
    use super::*;

    #[test]
    fn exact_object_export_spawns_outside_the_bound_source() {
        let scratch = tempfile::tempdir().unwrap();
        let source = scratch.path().join("historical source with spaces");
        fs::create_dir_all(source.join(".git/objects")).unwrap();
        let source = source.canonicalize().unwrap();
        let command = exact_object_export_command(&source, scratch.path()).unwrap();
        assert_eq!(command.get_current_dir(), Some(scratch.path()));
        assert!(!command.get_args().any(|argument| {
            argument
                .to_str()
                .is_some_and(|text| text.starts_with("--git-dir"))
        }));
        assert!(
            command
                .get_envs()
                .any(|(key, value)| { key == "GIT_OBJECT_DIRECTORY" && value.is_none() })
        );
        let alternate = command
            .get_envs()
            .find_map(|(key, value)| {
                (key == "GIT_ALTERNATE_OBJECT_DIRECTORIES")
                    .then_some(value)
                    .flatten()
            })
            .expect("only export resolves objects through the long alternate");
        assert!(alternate.to_string_lossy().starts_with('"'));
        assert!(alternate.to_string_lossy().ends_with("/.git/objects\""));
        let importing = historical_transport_git(scratch.path());
        assert!(
            importing.get_envs().any(|(key, value)| {
                key == "GIT_ALTERNATE_OBJECT_DIRECTORIES" && value.is_none()
            })
        );
        assert!(
            command
                .get_args()
                .any(|argument| argument == "--no-replace-objects")
        );
        assert!(
            command
                .get_envs()
                .any(|(key, value)| key == "GIT_NO_LAZY_FETCH"
                    && value == Some(std::ffi::OsStr::new("1")))
        );
    }
}
