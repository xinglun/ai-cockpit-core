use super::{Result, git};
use cockpit_core::Digest;
use cockpit_verification::committed_gate_manifest::{
    CommittedGateManifest, CommittedGateManifestEntry, REGISTERED_GATE_PATH,
};
use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

pub(super) fn read_committed_manifest(
    trusted_git: &Path,
    root: &Path,
    source: &str,
) -> Result<(CommittedGateManifest, Digest)> {
    let entry = CommittedGateManifestEntry::parse_ls_tree(&git(
        root,
        &["ls-tree", "-l", "-z", source, "--", REGISTERED_GATE_PATH],
    )?)?;
    let committed = entry.read_bytes(|oid, size| {
        cockpit_git::read_verified_exact_blob_with_git(
            trusted_git,
            root,
            oid,
            size,
            Duration::from_secs(10),
        )
        .map_err(|_| "committed_manifest_content_identity_not_proven")
    })?;
    let digest = Digest::sha256_bytes(committed.bytes());
    Ok((committed, digest))
}

pub(super) fn verify_exact_checkout(root: &Path, expected: &str) -> Result<()> {
    check_git_admin(root)?;
    let reported = PathBuf::from(git(root, &["rev-parse", "--show-toplevel"])?.trim());
    let common_dir = PathBuf::from(
        git(
            root,
            &["rev-parse", "--path-format=absolute", "--git-common-dir"],
        )?
        .trim(),
    );
    if reported.canonicalize().ok().as_deref() != Some(root)
        || common_dir.canonicalize().ok().as_ref() != Some(&root.join(".git"))
        || git(root, &["rev-parse", "--verify", "HEAD^{commit}"])?.trim() != expected
        || !git(
            root,
            &[
                "status",
                "--porcelain=v1",
                "-z",
                "--untracked-files=all",
                "--ignored=matching",
                "--ignore-submodules=none",
            ],
        )?
        .is_empty()
    {
        return Err("checkout_source_not_exact_and_clean");
    }
    Ok(())
}

fn check_git_admin(root: &Path) -> Result<()> {
    for path in [".git", ".git/info", ".git/objects", ".git/objects/info"] {
        let directory = root.join(path);
        if !fs::symlink_metadata(&directory).is_ok_and(|metadata| metadata.is_dir())
            || directory.canonicalize().ok().as_ref() != Some(&directory)
        {
            return Err("unmanaged_git_admin_directory");
        }
    }
    for path in [
        ".git/config.worktree",
        ".git/info/grafts",
        ".git/objects/info/alternates",
        ".git/objects/info/http-alternates",
    ] {
        if !matches!(fs::symlink_metadata(root.join(path)), Err(error) if error.kind() == std::io::ErrorKind::NotFound)
        {
            return Err("unmanaged_git_admin_file");
        }
    }
    let config = root.join(".git/config");
    if !fs::symlink_metadata(&config)
        .is_ok_and(|metadata| metadata.is_file() && metadata.len() <= 16 * 1024)
    {
        return Err("unmanaged_git_config");
    }
    let keys = git(
        root.parent().ok_or("checkout_parent_unavailable")?,
        &[
            "config",
            "--file",
            config.to_str().ok_or("git_config_path_not_unicode")?,
            "--no-includes",
            "--name-only",
            "--null",
            "--list",
        ],
    )?;
    if keys
        .strip_suffix('\0')
        .ok_or("git_config_inventory_incomplete")?
        .split('\0')
        .any(|key| {
            !matches!(
                key,
                "core.repositoryformatversion"
                    | "core.filemode"
                    | "core.bare"
                    | "core.logallrefupdates"
                    | "core.ignorecase"
                    | "core.precomposeunicode"
                    | "core.symlinks"
                    | "core.longpaths"
                    | "core.autocrlf"
                    | "core.safecrlf"
                    | "remote.origin.url"
                    | "remote.origin.fetch"
                    | "branch.main.remote"
                    | "branch.main.merge"
                    | "gc.auto"
            )
        })
    {
        return Err("unmanaged_git_config");
    }
    Ok(())
}

mod release;
pub(super) use release::observe_release_source;

mod release_driver;
pub(super) use release_driver::execute_release_tests_only;
