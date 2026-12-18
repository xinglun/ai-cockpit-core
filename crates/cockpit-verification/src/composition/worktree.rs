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
        let removed = git_worktree_mutation(repository_root, worktree, WorktreeMutation::Remove);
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

pub(super) enum WorktreeMutation<'a> {
    Add(&'a str),
    Remove,
}

pub(super) fn git_worktree_mutation(
    repository: &Path,
    worktree: &Path,
    mutation: WorktreeMutation<'_>,
) -> GitOutput {
    let operand = worktree.to_str();
    #[cfg(windows)]
    let normalized =
        windows_worktree_operand(worktree, matches!(mutation, WorktreeMutation::Add(_)));
    #[cfg(windows)]
    let operand = match normalized.as_ref() {
        Ok(Some(value)) => Some(value.as_str()),
        Ok(None) => operand,
        Err(()) => None,
    };
    let Some(operand) = operand else {
        return GitOutput {
            success: false,
            stdout: String::new(),
            stderr: "composition_worktree_git_operand_unverified".into(),
        };
    };
    match mutation {
        WorktreeMutation::Add(target) => git_command(
            repository,
            &["worktree", "add", "--detach", operand, target],
        ),
        WorktreeMutation::Remove => {
            git_command(repository, &["worktree", "remove", "--force", operand])
        }
    }
}

#[cfg(windows)]
fn windows_worktree_operand(worktree: &Path, adding: bool) -> Result<Option<String>, ()> {
    use std::os::windows::fs::MetadataExt;
    use std::path::{Component, Prefix};

    let mut components = worktree.components();
    let drive = match components.next() {
        Some(Component::Prefix(prefix)) => match prefix.kind() {
            Prefix::VerbatimDisk(drive) => drive,
            Prefix::Verbatim(_) | Prefix::VerbatimUNC(..) | Prefix::DeviceNS(_) => return Err(()),
            _ => return Ok(None),
        },
        _ => return Ok(None),
    };
    if components.next() != Some(Component::RootDir)
        || worktree.file_name().and_then(|name| name.to_str()) != Some("composition")
    {
        return Err(());
    }

    let parent = worktree.parent().ok_or(())?;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    let plain_directory = |path: &Path| {
        fs::symlink_metadata(path).is_ok_and(|metadata| {
            metadata.is_dir() && metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0
        })
    };
    let mut portable_parent = format!("{}:/", char::from(drive));
    for component in parent.components().skip(2) {
        let Component::Normal(name) = component else {
            return Err(());
        };
        let name = name.to_str().ok_or(())?;
        if !ordinary_windows_path_component(name) {
            return Err(());
        }
        if !portable_parent.ends_with('/') {
            portable_parent.push('/');
        }
        portable_parent.push_str(name);
    }
    let directory_end = portable_parent.len();
    if !portable_parent.ends_with('/') {
        portable_parent.push('/');
    }
    portable_parent.push_str("composition");
    const WIN32_PATH_LIMIT_WITH_NUL: usize = 260;
    if portable_parent.encode_utf16().count() >= WIN32_PATH_LIMIT_WITH_NUL {
        return Err(());
    }
    let portable_directory = Path::new(&portable_parent[..directory_end]);
    if !parent.ancestors().all(plain_directory)
        || !portable_directory.ancestors().all(plain_directory)
        || parent.canonicalize().ok().as_deref() != Some(parent)
        || portable_directory.canonicalize().ok().as_deref() != Some(parent)
    {
        return Err(());
    }
    let portable_operand = Path::new(&portable_parent);
    if adding {
        for path in [worktree, portable_operand] {
            if !matches!(fs::symlink_metadata(path), Err(error) if error.kind() == std::io::ErrorKind::NotFound)
            {
                return Err(());
            }
        }
    } else if !plain_directory(worktree)
        || !plain_directory(portable_operand)
        || worktree.canonicalize().ok().as_deref() != Some(worktree)
        || portable_operand.canonicalize().ok().as_deref() != Some(worktree)
    {
        return Err(());
    }
    Ok(Some(portable_parent))
}

#[cfg(windows)]
fn ordinary_windows_path_component(name: &str) -> bool {
    if name.is_empty()
        || name.ends_with(['.', ' '])
        || name.chars().any(|character| {
            character.is_control() || "<>:\"/|?*".contains(character) || character == char::from(92)
        })
    {
        return false;
    }
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end_matches(' ')
        .to_ascii_uppercase();
    if matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) {
        return false;
    }
    !stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"))
        .is_some_and(|unit| {
            matches!(
                unit,
                "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
}

#[cfg(all(windows, test))]
mod windows_worktree_operand_tests {
    use super::*;

    #[test]
    fn windows_git_worktree_operand_binds_reserved_absent_and_existing_leaf() {
        for name in [
            "NUL.txt", "com1.log", "COM¹", "aux .tmp", "conout$", "dot.", "space ",
        ] {
            assert!(!ordinary_windows_path_component(name), "{name}");
        }
        assert!(ordinary_windows_path_component("composition parent"));
        let temp = tempfile::tempdir().unwrap();
        let parent = temp.path().canonicalize().unwrap();
        let child = parent.join("composition");
        let portable = windows_worktree_operand(&child, true).unwrap().unwrap();
        assert!(portable.contains(":/"));
        assert!(!portable.starts_with(char::from(92)));
        assert_eq!(windows_worktree_operand(&child, false), Err(()));
        fs::create_dir(&child).unwrap();
        assert_eq!(windows_worktree_operand(&child, true), Err(()));
        assert_eq!(windows_worktree_operand(&child, false), Ok(Some(portable)));
        assert_eq!(
            windows_worktree_operand(&parent.join("another"), true),
            Err(())
        );
        assert_eq!(
            windows_worktree_operand(&parent.join("missing/composition"), true),
            Err(())
        );
        let unsupported = format!(
            "{slash}{slash}?{slash}UNC{slash}unused{slash}share{slash}composition",
            slash = char::from(92)
        );
        assert_eq!(
            windows_worktree_operand(Path::new(&unsupported), true),
            Err(())
        );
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
