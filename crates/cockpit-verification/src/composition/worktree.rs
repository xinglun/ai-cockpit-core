use super::*;

pub(super) struct CompositionWorktreeGuard {
    pub(super) repository_root: PathBuf,
    pub(super) worktree: PathBuf,
    pub(super) parent: PathBuf,
    pub(super) registered: bool,
    pub(super) armed: bool,
}

impl CompositionWorktreeGuard {
    pub(super) fn new(repository_root: PathBuf, worktree: PathBuf, parent: PathBuf) -> Self {
        Self {
            repository_root,
            worktree,
            parent,
            registered: false,
            armed: true,
        }
    }

    pub(super) fn mark_registered(&mut self) {
        self.registered = true;
    }

    pub(super) fn cleanup(&mut self) -> CompositionCleanup {
        self.armed = false;
        cleanup_worktree(
            &self.repository_root,
            &self.worktree,
            &self.parent,
            self.registered,
        )
    }

    pub(super) fn preserve(&mut self) {
        self.armed = false;
    }
}

impl Drop for CompositionWorktreeGuard {
    fn drop(&mut self) {
        if self.armed {
            let _ = cleanup_worktree(
                &self.repository_root,
                &self.worktree,
                &self.parent,
                self.registered,
            );
        }
    }
}

pub(super) fn cleanup_worktree(
    repository_root: &Path,
    worktree: &Path,
    parent: &Path,
    worktree_registered: bool,
) -> CompositionCleanup {
    let mut errors = Vec::new();
    let mut remove_parent = !worktree_registered;
    if worktree_registered {
        let removed = git_command(
            repository_root,
            &[
                "worktree",
                "remove",
                "--force",
                worktree.to_str().unwrap_or_default(),
            ],
        );
        if removed.success {
            remove_parent = true;
        } else {
            errors.push(format!(
                "git_worktree_remove_failed:{}",
                bounded(&removed.stderr)
            ));
        }
    }
    if remove_parent
        && let Err(error) = fs::remove_dir_all(parent)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        errors.push(format!("parent_remove_failed:{error}"));
    }
    CompositionCleanup {
        attempted: true,
        removed: errors.is_empty(),
        error: (!errors.is_empty()).then(|| errors.join(";")),
    }
}

pub(super) struct GitOutput {
    pub(super) success: bool,
    pub(super) stdout: String,
    pub(super) stderr: String,
}

pub(super) fn git_command(root: &Path, args: &[&str]) -> GitOutput {
    match Command::new("git")
        .args(["-C"])
        .arg(root)
        .args(args)
        .output()
    {
        Ok(output) => GitOutput {
            success: output.status.success(),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: bounded_bytes(&output.stderr),
        },
        Err(error) => GitOutput {
            success: false,
            stdout: String::new(),
            stderr: error.to_string(),
        },
    }
}

pub(super) fn bounded(value: &str) -> String {
    value.chars().take(MAX_OUTPUT_BYTES).collect()
}

pub(super) fn bounded_bytes(value: &[u8]) -> String {
    String::from_utf8_lossy(&value[..value.len().min(MAX_OUTPUT_BYTES)]).into_owned()
}

pub(super) fn decode_hex_bounded(value: &str) -> String {
    let mut decoded = Vec::with_capacity(value.len() / 2);
    for pair in value.as_bytes().chunks(2) {
        if pair.len() != 2 {
            break;
        }
        let Some(high) = hex_value(pair[0]) else {
            return String::new();
        };
        let Some(low) = hex_value(pair[1]) else {
            return String::new();
        };
        decoded.push((high << 4) | low);
        if decoded.len() >= MAX_OUTPUT_BYTES {
            break;
        }
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

pub(super) fn hex_value(value: u8) -> Option<u8> {
    match value {
        b'0'..=b'9' => Some(value - b'0'),
        b'a'..=b'f' => Some(value - b'a' + 10),
        b'A'..=b'F' => Some(value - b'A' + 10),
        _ => None,
    }
}
