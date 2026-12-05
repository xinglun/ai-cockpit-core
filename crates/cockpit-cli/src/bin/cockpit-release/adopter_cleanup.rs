use std::{fs, io::ErrorKind, path::PathBuf};

use anyhow::{Result, ensure};
use clap::Args;

#[derive(Debug, Args)]
pub(crate) struct Inputs {
    #[arg(long)]
    pub(crate) parent: PathBuf,
    #[arg(long)]
    pub(crate) root: PathBuf,
    #[arg(long)]
    pub(crate) device_inode: String,
    #[arg(long)]
    pub(crate) report: bool,
}

#[cfg(any(unix, windows))]
#[derive(Default, serde::Serialize)]
pub(crate) struct Report {
    pub(crate) validated: bool,
    pub(crate) removed: bool,
    pub(crate) reason: String,
}

#[cfg(any(unix, windows))]
pub(crate) fn run(inputs: Inputs) -> Result<()> {
    let (report, result) = cleanup(&inputs);
    if inputs.report {
        println!("{}", serde_json::to_string(&report)?);
    } else if result.is_ok() {
        println!(
            "{}",
            if report.validated {
                "removed"
            } else {
                "absent"
            }
        );
    }
    result
}

#[cfg(any(unix, windows))]
pub(crate) fn cleanup(inputs: &Inputs) -> (Report, Result<()>) {
    cleanup_for(inputs, "ai-cockpit-adopter-acceptance.")
}

#[cfg(any(
    target_os = "linux",
    target_os = "macos",
    all(windows, target_arch = "x86_64")
))]
pub(crate) fn cleanup_upgrade(inputs: &Inputs) -> (Report, Result<()>) {
    cleanup_upgrade_with(inputs, |root| fs::remove_dir_all(root))
}

#[cfg(any(unix, windows))]
fn cleanup_for(inputs: &Inputs, prefix: &str) -> (Report, Result<()>) {
    cleanup_with(inputs, prefix, |root| fs::remove_dir_all(root))
}

#[cfg(any(
    target_os = "linux",
    target_os = "macos",
    all(windows, target_arch = "x86_64")
))]
pub(crate) fn cleanup_upgrade_with(
    inputs: &Inputs,
    remove: impl FnMut(&std::path::Path) -> std::io::Result<()>,
) -> (Report, Result<()>) {
    cleanup_with(inputs, "ai-cockpit-n-minus-one.", remove)
}

#[cfg(any(unix, windows))]
fn cleanup_with(
    inputs: &Inputs,
    prefix: &str,
    remove: impl FnMut(&std::path::Path) -> std::io::Result<()>,
) -> (Report, Result<()>) {
    let mut report = Report::default();
    let result = remove_run_root(inputs, &mut report, prefix, remove);
    if let Err(error) = &result {
        report.reason = if report.validated {
            "validated run_root removal failed".into()
        } else {
            error.to_string()
        };
    }
    (report, result)
}

#[cfg(any(unix, windows))]
fn remove_run_root(
    inputs: &Inputs,
    report: &mut Report,
    prefix: &str,
    mut remove: impl FnMut(&std::path::Path) -> std::io::Result<()>,
) -> Result<()> {
    ensure!(
        inputs.parent.is_dir(),
        "run_root parent directory is missing"
    );
    if inputs.report
        && matches!(fs::symlink_metadata(&inputs.root), Err(error) if error.kind() == ErrorKind::NotFound)
    {
        report.removed = true;
        report.reason = "run_root was already absent".into();
        return Ok(());
    }
    let parent = inputs
        .parent
        .canonicalize()
        .map_err(|_| anyhow::anyhow!("run_root parent could not be canonicalized"))?;
    ensure!(
        safe_run_parent(&parent),
        "run_root safety boundary rejected the path"
    );
    ensure!(
        inputs
            .root
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with(prefix)),
        "run_root basename did not match the acceptance temp boundary"
    );
    let validate = || -> Result<bool> {
        let metadata = match fs::symlink_metadata(&inputs.root) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(false),
            Err(error) => return Err(error.into()),
        };
        ensure!(
            metadata.is_dir(),
            "run_root is not the original regular directory"
        );
        ensure!(
            directory_identity(&inputs.root)? == inputs.device_inode,
            "run_root device/inode identity changed"
        );
        let canonical_root = inputs
            .root
            .canonicalize()
            .map_err(|_| anyhow::anyhow!("run_root could not be canonicalized"))?;
        ensure!(
            canonical_root.parent() == Some(parent.as_path())
                && canonical_root
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with(prefix)),
            "run_root name or parent did not match the acceptance temp boundary"
        );
        Ok(true)
    };
    if !validate()? {
        report.removed = true;
        report.reason = "run_root was already absent".into();
        return Ok(());
    }
    report.validated = true;
    for attempt in 0..5 {
        match remove(&inputs.root) {
            Ok(()) => {
                ensure!(!validate()?, "run_root remained after removal");
                break;
            }
            Err(error) if attempt == 4 => {
                return Err(anyhow::anyhow!(
                    "validated run_root removal failed: {error}"
                ));
            }
            Err(_) => {
                std::thread::sleep(std::time::Duration::from_millis(200));
                if !validate()? {
                    break;
                }
            }
        }
    }
    report.removed = true;
    report.reason = "validated run_root removed".into();
    Ok(())
}

#[cfg(not(any(unix, windows)))]
pub(crate) fn run(_inputs: Inputs) -> Result<()> {
    anyhow::bail!("native adopter cleanup requires a supported directory identity")
}

pub(crate) fn remove_install_worktree(
    root: &std::path::Path,
    worktree: &std::path::Path,
) -> Result<()> {
    ensure!(
        root.is_absolute()
            && root.file_name().is_some_and(|name| name
                .as_encoded_bytes()
                .starts_with(b"ai-cockpit-adopter-acceptance."))
            && fs::symlink_metadata(root)?.is_dir()
            && worktree == root.join("adopter")
            && worktree.canonicalize()?.parent() == Some(root.canonicalize()?.as_path()),
        "install worktree is outside the acceptance temp boundary"
    );
    remove_pinned_worktree(worktree, &directory_identity(worktree)?)
}

pub(crate) fn remove_upgrade_worktree(
    root: &std::path::Path,
    worktree: &std::path::Path,
    expected_identity: &str,
) -> Result<()> {
    ensure!(
        root.is_absolute()
            && root.file_name().is_some_and(|name| name
                .as_encoded_bytes()
                .starts_with(b"ai-cockpit-n-minus-one."))
            && fs::symlink_metadata(root)?.is_dir()
            && (worktree == root.join("adopter") || worktree == root.join("old-control"))
            && worktree.canonicalize()?.parent() == Some(root.canonicalize()?.as_path())
            && directory_identity(worktree)? == expected_identity,
        "upgrade worktree is outside the acceptance temp boundary"
    );
    remove_pinned_worktree(worktree, expected_identity)
}

fn remove_pinned_worktree(worktree: &std::path::Path, original: &str) -> Result<()> {
    for attempt in 0..5 {
        let current = match fs::symlink_metadata(worktree) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error.into()),
        };
        ensure!(
            current.is_dir(),
            "install worktree is not the original regular directory"
        );
        ensure!(
            directory_identity(worktree)? == original,
            "install worktree identity changed"
        );
        match fs::remove_dir_all(worktree) {
            Ok(()) => {
                ensure!(
                    matches!(fs::symlink_metadata(worktree), Err(error) if error.kind() == ErrorKind::NotFound),
                    "install worktree remained after removal"
                );
                return Ok(());
            }
            Err(error) if attempt == 4 => return Err(error.into()),
            Err(_) => std::thread::sleep(std::time::Duration::from_millis(200)),
        }
    }
    unreachable!("bounded cleanup attempts always return")
}

#[cfg(unix)]
pub(crate) fn safe_run_parent(path: &std::path::Path) -> bool {
    path.parent().is_some()
}

#[cfg(windows)]
pub(crate) fn safe_run_parent(path: &std::path::Path) -> bool {
    crate::adopter_platform::local_drive(path)
}

#[cfg(unix)]
pub(crate) fn directory_identity(path: &std::path::Path) -> Result<String> {
    use std::os::unix::fs::MetadataExt;
    let metadata = fs::symlink_metadata(path)?;
    ensure!(
        metadata.is_dir(),
        "run_root is not the original regular directory"
    );
    Ok(format!("{}\t{}", metadata.dev(), metadata.ino()))
}

#[cfg(windows)]
pub(crate) fn directory_identity(path: &std::path::Path) -> Result<String> {
    use std::os::windows::fs::MetadataExt;
    let metadata = fs::symlink_metadata(path)?;
    ensure!(
        metadata.is_dir() && metadata.file_attributes() & 0x400 == 0,
        "run_root is not the original regular directory"
    );
    let [volume, file] = cockpit_repository::read_pinned_directory_identity(path)
        .map_err(|error| anyhow::anyhow!("{error}"))?;
    Ok(format!("win32:{volume:016x}:{file:016x}"))
}

#[cfg(windows)]
pub(crate) fn is_windows_identity(value: &str) -> bool {
    value
        .strip_prefix("win32:")
        .and_then(|value| value.split_once(':'))
        .is_some_and(|(volume, file)| {
            [volume, file].into_iter().all(|field| {
                field.len() == 16
                    && field
                        .bytes()
                        .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
            })
        })
}

#[cfg(not(any(unix, windows)))]
fn directory_identity(_path: &std::path::Path) -> Result<String> {
    anyhow::bail!("install worktree identity is unsupported on this platform")
}

#[cfg(all(test, windows, target_arch = "x86_64"))]
mod windows_upgrade_tests {
    use std::os::windows::fs::OpenOptionsExt;

    use super::*;

    #[test]
    fn upgrade_cleanup_reports_a_validated_but_locked_run_root() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().join("ai-cockpit-n-minus-one.locked");
        fs::create_dir(&root).unwrap();
        let retained = root.join("retained");
        fs::write(&retained, b"fixture").unwrap();
        let lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&retained)
            .unwrap();
        let device_inode = directory_identity(&root).unwrap();
        let inputs = Inputs {
            parent: fixture.path().to_path_buf(),
            root,
            device_inode,
            report: true,
        };
        let (report, removed) = cleanup_upgrade(&inputs);
        assert!(removed.is_err());
        assert!(report.validated);
        assert!(!report.removed);
        assert_eq!(report.reason, "validated run_root removal failed");
        drop(lock);
        assert_eq!(fs::read(retained).unwrap(), b"fixture");
        let (report, removed) = cleanup_upgrade(&inputs);
        assert!(removed.is_ok(), "{removed:?}");
        assert!(report.validated && report.removed);
    }
}

#[cfg(all(test, any(unix, windows)))]
mod install_cleanup_tests {
    use super::*;

    #[test]
    fn install_cleanup_retries_a_transient_removal_error_and_preserves_neighbors() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture
            .path()
            .join("ai-cockpit-adopter-acceptance.transient");
        let neighbor = fixture.path().join("neighbor");
        fs::create_dir(&root).unwrap();
        fs::write(&neighbor, b"keep").unwrap();
        let input = Inputs {
            parent: fixture.path().to_path_buf(),
            device_inode: directory_identity(&root).unwrap(),
            root,
            report: true,
        };
        let mut attempts = 0;
        let (report, removal) = cleanup_with(&input, "ai-cockpit-adopter-acceptance.", |path| {
            attempts += 1;
            if attempts == 1 {
                return Err(std::io::Error::from(ErrorKind::PermissionDenied));
            }
            fs::remove_dir_all(path)
        });
        removal.expect("cleanup succeeds after a transient error");
        assert_eq!(attempts, 2);
        assert!(report.validated && report.removed);
        assert!(!input.root.exists());
        assert_eq!(fs::read(neighbor).unwrap(), b"keep");
    }

    #[test]
    fn install_cleanup_reports_a_persistent_removal_error_and_leaves_the_target() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().join("ai-cockpit-adopter-acceptance.blocked");
        let neighbor = fixture.path().join("neighbor");
        fs::create_dir(&root).unwrap();
        fs::write(root.join("record"), b"preserve").unwrap();
        fs::write(&neighbor, b"keep").unwrap();
        let input = Inputs {
            parent: fixture.path().to_path_buf(),
            device_inode: directory_identity(&root).unwrap(),
            root,
            report: true,
        };
        let mut attempts = 0;
        let (report, removal) = cleanup_with(&input, "ai-cockpit-adopter-acceptance.", |_| {
            attempts += 1;
            Err(std::io::Error::from(ErrorKind::PermissionDenied))
        });
        assert!(removal.is_err());
        assert_eq!(attempts, 5);
        assert!(report.validated && !report.removed);
        assert_eq!(report.reason, "validated run_root removal failed");
        assert_eq!(fs::read(input.root.join("record")).unwrap(), b"preserve");
        assert_eq!(fs::read(neighbor).unwrap(), b"keep");
    }
}
