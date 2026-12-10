use super::*;

fn source_tree_digest(snapshot: &RepositorySnapshot) -> Result<Digest, ObserverError> {
    let source_changed = snapshot
        .changed_paths
        .iter()
        .any(|path| path != ".ai" && !path.starts_with(".ai/"));
    if !source_changed && let Some(captured) = &snapshot.source_tree_digest {
        return captured.parse().map_err(|_| ObserverError::State {
            path: snapshot.git_root.clone(),
            message: "captured source tree digest is invalid".into(),
        });
    }
    let output = cockpit_git::observation_command()
        .arg("-C")
        .arg(&snapshot.git_root)
        .args(["ls-files", "-s"])
        .output()
        .map_err(|source| ObserverError::Read {
            path: snapshot.git_root.clone(),
            source,
        })?;
    if !output.status.success() {
        return Err(ObserverError::State {
            path: snapshot.git_root.clone(),
            message: "cannot enumerate the repository source tree".into(),
        });
    }
    let mut entries = BTreeMap::<String, (String, String)>::new();
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        let Some((metadata, path)) = line.split_once('\t') else {
            continue;
        };
        let Some(path) = stable_source_path(path) else {
            continue;
        };
        let mut fields = metadata.split_whitespace();
        let (Some(mode), Some(object_id)) = (fields.next(), fields.next()) else {
            continue;
        };
        entries.insert(path, (mode.to_owned(), object_id.to_owned()));
    }

    if source_changed {
        let status = cockpit_git::observation_command()
            .arg("-C")
            .arg(&snapshot.git_root)
            .args(["status", "--short", "--untracked-files=all"])
            .output()
            .map_err(|source| ObserverError::Read {
                path: snapshot.git_root.clone(),
                source,
            })?;
        if !status.status.success() {
            return Err(ObserverError::State {
                path: snapshot.git_root.clone(),
                message: "cannot inspect the source working tree".into(),
            });
        }
        let mut changes = BTreeMap::<String, bool>::new();
        for line in String::from_utf8_lossy(&status.stdout).lines() {
            let Some(raw_path) = line.get(3..) else {
                continue;
            };
            let code = line.get(..2).unwrap_or("  ");
            if code.contains('R')
                && let Some((source, target)) = raw_path.rsplit_once(" -> ")
            {
                if let Some(source) = stable_source_path(source) {
                    changes.insert(source, false);
                }
                if let Some(target) = stable_source_path(target) {
                    changes.insert(target, true);
                }
                continue;
            }
            if let Some(path) = stable_source_path(raw_path) {
                changes.insert(path, !code.contains('D'));
            }
        }
        let paths = changes
            .iter()
            .filter_map(|(path, present)| {
                if !present {
                    return None;
                }
                let candidate = snapshot.git_root.join(path);
                let metadata = fs::symlink_metadata(candidate).ok()?;
                (metadata.file_type().is_file() || metadata.file_type().is_symlink())
                    .then_some(path.clone())
            })
            .collect::<Vec<_>>();
        let hashes = git_hash_object_paths(&snapshot.git_root, &paths)?;
        for (path, present) in changes {
            if !present {
                entries.remove(&path);
                continue;
            }
            let Some(object_id) = hashes.get(&path) else {
                entries.remove(&path);
                continue;
            };
            entries.insert(
                path.clone(),
                (
                    worktree_mode(&snapshot.git_root.join(path)),
                    object_id.clone(),
                ),
            );
        }
    }

    let mut hasher = Sha256::new();
    for (path, (mode, object_id)) in entries {
        hasher.update(path.as_bytes());
        hasher.update([0]);
        hasher.update(format!("{mode} {object_id} 0\t{path}").as_bytes());
        hasher.update([0]);
    }
    Ok(Digest::sha256_bytes(&hasher.finalize()))
}

fn stable_source_path(raw: &str) -> Option<String> {
    let path = raw.trim().trim_matches('"').replace('\\', "/");
    if path == ".ai" || path.starts_with(".ai/") || path.is_empty() {
        return None;
    }
    let candidate = Path::new(&path);
    if candidate.is_absolute()
        || candidate
            .components()
            .any(|component| matches!(component, std::path::Component::ParentDir))
    {
        return None;
    }
    Some(path)
}

fn git_hash_object_paths(
    root: &Path,
    paths: &[String],
) -> Result<BTreeMap<String, String>, ObserverError> {
    if paths.is_empty() {
        return Ok(BTreeMap::new());
    }
    let mut child = cockpit_git::observation_command()
        .arg("-C")
        .arg(root)
        .args(["hash-object", "--no-filters", "--stdin-paths"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|source| ObserverError::Read {
            path: root.to_path_buf(),
            source,
        })?;
    {
        let Some(stdin) = child.stdin.as_mut() else {
            return Err(ObserverError::State {
                path: root.to_path_buf(),
                message: "cannot open git hash-object input".into(),
            });
        };
        for path in paths {
            stdin
                .write_all(path.as_bytes())
                .and_then(|_| stdin.write_all(b"\n"))
                .map_err(|source| ObserverError::Read {
                    path: root.to_path_buf(),
                    source,
                })?;
        }
    }
    let output = child
        .wait_with_output()
        .map_err(|source| ObserverError::Read {
            path: root.to_path_buf(),
            source,
        })?;
    if !output.status.success() {
        return Err(ObserverError::State {
            path: root.to_path_buf(),
            message: String::from_utf8_lossy(&output.stderr).trim().into(),
        });
    }
    let hashes = String::from_utf8_lossy(&output.stdout);
    Ok(paths
        .iter()
        .zip(hashes.lines())
        .map(|(path, hash)| (path.clone(), hash.to_owned()))
        .collect())
}

fn worktree_mode(path: &Path) -> String {
    let Ok(metadata) = fs::symlink_metadata(path) else {
        return "000000".into();
    };
    if metadata.file_type().is_symlink() {
        return "120000".into();
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o111 != 0 {
            return "100755".into();
        }
    }
    "100644".into()
}

pub fn snapshot_digest(snapshot: &RepositorySnapshot) -> Result<Digest, ObserverError> {
    let mut stable = snapshot.clone();
    stable.root = PathBuf::from(".");
    stable.git_root = PathBuf::from(".");
    stable.head = None;
    stable.git_calls = 0;
    stable.tree_digest = source_tree_digest(snapshot)?.to_string();
    stable.diff_digest =
        "sha256:e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855".into();
    stable.files_read = 0;
    stable.files_hashed = 0;
    stable.changed_paths.clear();
    stable
        .change_evidence
        .retain(|change| !change.path.starts_with(".ai/"));
    cockpit_protocol::digest_json(&serde_json::json!({
        "repositoryId": repository_id(&snapshot.root),
        "sourceSnapshot": stable,
    }))
    .map_err(|error| ObserverError::State {
        path: snapshot.root.join(".ai"),
        message: error.to_string(),
    })
}

pub fn verification_input_snapshot(
    root: &Path,
    work_item_id: Option<&str>,
) -> Result<RepositorySnapshot, ObserverError> {
    let capture = |root: &Path| {
        cockpit_git::GitRepository::discover(root)
            .and_then(|git| git.snapshot())
            .map_err(|error| ObserverError::State {
                path: root.to_owned(),
                message: error.to_string(),
            })
    };
    match work_item_id {
        Some(id) => lifecycle_lock_guard::read_committed(root, id, capture),
        None => capture(root),
    }
}

pub fn verification_recording_snapshot(
    input: &RepositorySnapshot,
    final_snapshot: &RepositorySnapshot,
) -> RepositorySnapshot {
    let mut recording = final_snapshot.clone();
    let has_captured_clean_source = |snapshot: &RepositorySnapshot| {
        snapshot.source_tree_digest.is_some()
            && snapshot
                .changed_paths
                .iter()
                .all(|path| path == ".ai" || path.starts_with(".ai/"))
    };
    if has_captured_clean_source(input)
        && has_captured_clean_source(final_snapshot)
        && let (Ok(before), Ok(after)) = (snapshot_digest(input), snapshot_digest(final_snapshot))
        && before == after
    {
        recording.changed_paths = input.changed_paths.clone();
    }
    recording
}
