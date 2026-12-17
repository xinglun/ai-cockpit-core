use anyhow::{Context, Result, ensure};
use cockpit_core::Digest;
use std::{
    fs,
    path::{Path, PathBuf},
};

fn full_object_id(value: &str) -> bool {
    value.len() == 40
        && value.bytes().any(|b| b != b'0')
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub(crate) fn audit_cargo_home(root: &Path, cargo_home: &Path) -> Result<()> {
    ensure!(
        cargo_home.is_absolute()
            && cargo_home.canonicalize()? == cargo_home
            && cargo_home.is_dir()
            && !cargo_home.starts_with(root)
            && !root.starts_with(cargo_home),
        "Release test Cargo home must be a canonical disjoint cache"
    );
    for name in ["config", "config.toml", "credentials", "credentials.toml"] {
        ensure!(
            fs::symlink_metadata(cargo_home.join(name))
                .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound),
            "unreviewed Cargo home settings or credentials are visible"
        );
    }
    audit_chain(cargo_home, None)?;
    Ok(())
}

const ROOT_TOML: &str = ".cargo/config.toml";
const REVIEWED_RELEASE_STAGE_ALIAS: &str =
    "sha256:d00c61ebedd9ab42e7dab564448084d54bc206d3835612242fb173bc4b1efa63";
const MAX_ALIAS_CONFIG_BYTES: u64 = 4096;

fn visible_configuration(directory: &Path, name: &str) -> Result<Option<PathBuf>> {
    let home = directory.join(".cargo");
    match fs::symlink_metadata(&home) {
        Ok(metadata) => ensure!(
            metadata.is_dir() && home.canonicalize()? == home,
            "Cargo can see a noncanonical configuration directory"
        ),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    }
    let file = home.join(name);
    match fs::symlink_metadata(&file) {
        Ok(metadata) => {
            ensure!(
                metadata.is_file() && file.canonicalize()? == file,
                "Cargo can see a noncanonical configuration file"
            );
            Ok(Some(file))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn reviewed_file_bytes(root: &Path, file: &Path) -> Result<Vec<u8>> {
    ensure!(
        fs::symlink_metadata(file)?.len() <= MAX_ALIAS_CONFIG_BYTES,
        "candidate Cargo alias configuration exceeds its review limit"
    );
    let bytes = crate::read_bounded_regular(root, file)?;
    ensure!(
        Digest::sha256_bytes(&bytes).as_str() == REVIEWED_RELEASE_STAGE_ALIAS,
        "candidate Cargo alias configuration differs from reviewed bytes"
    );
    Ok(bytes)
}

fn audit_chain(start: &Path, repository_root: Option<&Path>) -> Result<Option<Vec<u8>>> {
    ensure!(
        start.is_absolute(),
        "Cargo invocation context must be canonical"
    );
    let mut reviewed_root = None;
    for directory in start.ancestors() {
        ensure!(
            visible_configuration(directory, "config")?.is_none(),
            "unreviewed legacy Cargo configuration is visible to the source worker"
        );
        if let Some(file) = visible_configuration(directory, "config.toml")? {
            ensure!(
                Some(directory) == repository_root,
                "unreviewed ancestor or nested Cargo configuration is visible to the source worker"
            );
            reviewed_root = Some(reviewed_file_bytes(directory, &file)?);
        }
    }
    Ok(reviewed_root)
}

pub(crate) fn audit_committed_source(
    root: &Path,
    revision: &str,
    mut git: impl FnMut(&[&str]) -> Result<Vec<u8>>,
) -> Result<Option<Digest>> {
    let reviewed = audit_chain(root, Some(root))?;
    let entry = git(&["ls-tree", "-z", revision, "--", ROOT_TOML])?;
    let record = std::str::from_utf8(&entry)?;
    if let Some(reviewed) = reviewed {
        let line = record
            .strip_suffix('\0')
            .context("reviewed Cargo config is not committed")?;
        let (meta, path) = line
            .split_once('\t')
            .context("malformed committed Cargo configuration entry")?;
        let ids = meta.split_ascii_whitespace().collect::<Vec<_>>();
        ensure!(
            path == ROOT_TOML
                && matches!(ids.as_slice(),
                ["100644", "blob", oid] if full_object_id(oid)),
            "Cargo configuration is not the one committed regular alias file"
        );
        let committed = git(&["cat-file", "blob", ids[2]])?;
        ensure!(
            committed == reviewed,
            "candidate Cargo alias does not match the exact committed source"
        );
        return Ok(Some(Digest::sha256_bytes(&reviewed)));
    }
    ensure!(
        record.is_empty(),
        "committed Cargo configuration is absent from the candidate checkout"
    );
    Ok(None)
}

pub(crate) fn audit_invocation_scope(
    root: &Path,
    scratch: &Path,
    command: &[String],
) -> Result<()> {
    audit_chain(root, Some(root))?;
    audit_chain(&scratch.canonicalize()?, None)?;
    for manifest in super::registered_test_environment::registered_manifest_paths(command)? {
        let path = root.join(manifest);
        ensure!(
            fs::symlink_metadata(&path)?.is_file() && path.canonicalize()? == path,
            "registered Cargo manifest is not a regular file in the candidate"
        );
        let directory = path
            .parent()
            .context("registered Cargo manifest lacks a directory")?;
        audit_chain(directory, Some(root))?;
    }
    Ok(())
}
