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

pub fn audit_cargo_home(root: &Path, cargo_home: &Path) -> Result<()> {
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
    let bytes = read_diagnostic_regular(root, file, MAX_ALIAS_CONFIG_BYTES)?;
    ensure!(
        Digest::sha256_bytes(&bytes).as_str() == REVIEWED_RELEASE_STAGE_ALIAS,
        "candidate Cargo alias configuration differs from reviewed bytes"
    );
    Ok(bytes)
}

pub fn read_diagnostic_regular(root: &Path, file: &Path, limit: u64) -> Result<Vec<u8>> {
    ensure!(
        file.starts_with(root),
        "Release diagnostic source file is outside its root"
    );
    let meta = fs::symlink_metadata(file)?;
    ensure!(
        meta.is_file() && meta.len() <= limit,
        "Release diagnostic source requires a bounded regular file"
    );
    let bytes = read_diagnostic_payload(root, file, limit)?;
    ensure!(
        bytes.len() as u64 == meta.len(),
        "Release diagnostic source changed while reading"
    );
    Ok(bytes)
}

#[cfg(unix)]
fn read_diagnostic_payload(root: &Path, file: &Path, _: u64) -> Result<Vec<u8>> {
    let relative = file
        .strip_prefix(root)
        .context("hosted evidence escapes its repository")?;
    cockpit_verification::gate_plan::read_hosted_evidence(root, relative)
        .context("read pinned hosted evidence")
}

#[cfg(windows)]
fn read_diagnostic_payload(root: &Path, file: &Path, limit: u64) -> Result<Vec<u8>> {
    use std::{
        io::Read,
        os::windows::fs::{MetadataExt, OpenOptionsExt},
    };
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    let parent = file
        .parent()
        .context("candidate Cargo alias has no configuration directory")?;
    ensure!(
        file.starts_with(root)
            && parent.canonicalize()? == parent
            && fs::symlink_metadata(parent)?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0
            && file.canonicalize()? == file,
        "Release diagnostic source uses a noncanonical or redirected path"
    );
    let handle = fs::OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(file)?;
    let meta = handle.metadata()?;
    ensure!(
        meta.is_file()
            && meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0
            && meta.len() <= limit,
        "Release diagnostic source must be a bounded non-reparse regular file"
    );
    let mut bytes = Vec::new();
    handle
        .take(limit.saturating_add(1))
        .read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 == meta.len(),
        "Release diagnostic source changed while reading"
    );
    Ok(bytes)
}

#[cfg(not(any(unix, windows)))]
fn read_diagnostic_payload(_root: &Path, _file: &Path, _limit: u64) -> Result<Vec<u8>> {
    anyhow::bail!("Release diagnostic source cannot be verified on this host")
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

pub fn audit_committed_source(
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

pub fn audit_invocation_paths(root: &Path, scratch: &Path, manifests: &[&Path]) -> Result<()> {
    audit_chain(root, Some(root))?;
    audit_chain(&scratch.canonicalize()?, None)?;
    for manifest in manifests {
        ensure!(
            !manifest.is_absolute()
                && !manifest.as_os_str().is_empty()
                && manifest
                    .components()
                    .all(|part| matches!(part, std::path::Component::Normal(_))),
            "registered Cargo manifest must stay inside the candidate"
        );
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_native_diagnostic_reads_exact_regular_bytes_under_the_known_root() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let checkout = root.join("checkout");
        fs::create_dir(&checkout).unwrap();
        let file = checkout.join("Cargo.lock");
        let bytes = b"native bytes\r\n";
        fs::write(&file, bytes).unwrap();
        assert_eq!(
            read_diagnostic_regular(&checkout, &file, bytes.len() as u64).unwrap(),
            bytes
        );
        assert!(read_diagnostic_regular(&checkout, &file, (bytes.len() - 1) as u64).is_err());
        assert!(read_diagnostic_regular(&checkout, &checkout, 4096).is_err());
        assert!(read_diagnostic_regular(&root.join("foreign"), &file, 4096).is_err());
    }

    #[test]
    fn exact_committed_release_cargo_alias_is_read_on_the_current_host() {
        use std::process::Command;
        const ALIAS: &[u8] =
            b"[alias]\ncoverage = [\"llvm-cov\", \"--locked\", \"--no-cfg-coverage\"]\n";
        let private = tempfile::tempdir().unwrap();
        let source = private.path().canonicalize().unwrap();
        let git = |args: &[&str]| -> Result<Vec<u8>> {
            let output = Command::new("git")
                .current_dir(&source)
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env(
                    "GIT_CONFIG_GLOBAL",
                    if cfg!(windows) { "NUL" } else { "/dev/null" },
                )
                .args(["--no-replace-objects", "-c", "core.autocrlf=false"])
                .args(args)
                .output()?;
            ensure!(
                output.status.success(),
                "temporary Cargo-alias Git fixture failed"
            );
            Ok(output.stdout)
        };
        git(&["init", "--quiet", "--template="]).unwrap();
        fs::create_dir(source.join(".cargo")).unwrap();
        let file = source.join(ROOT_TOML);
        fs::write(&file, ALIAS).unwrap();
        git(&["add", "--", ROOT_TOML]).unwrap();
        git(&[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.hooksPath=.git/disabled-test-hooks",
            "commit",
            "--quiet",
            "-m",
            "known Cargo alias",
        ])
        .unwrap();
        let head = String::from_utf8(git(&["rev-parse", "--verify", "HEAD"]).unwrap()).unwrap();
        let admitted = audit_committed_source(&source, head.trim_end(), &git).unwrap();
        assert_eq!(admitted.unwrap().as_str(), REVIEWED_RELEASE_STAGE_ALIAS);
        fs::write(&file, b"# different alias bytes").unwrap();
        assert!(audit_committed_source(&source, head.trim_end(), &git).is_err());
    }

    #[test]
    fn release_initial_fetch_fence_rejects_nested_and_private_home_configuration() {
        let private = tempfile::tempdir().unwrap();
        let exact = private.path().canonicalize().unwrap();
        let source = exact.join("source");
        let scratch = exact.join("scratch");
        let home = scratch.join("cargo-home");
        let nested = source.join("tests/ci/gate-plan-artifact");
        fs::create_dir_all(&nested).unwrap();
        fs::create_dir_all(&home).unwrap();
        let manifest = Path::new("tests/ci/gate-plan-artifact/Cargo.toml");
        fs::File::create(source.join(manifest)).unwrap();

        assert!(audit_invocation_paths(&source, &scratch, &[manifest]).is_ok());
        assert!(audit_cargo_home(&source, &home).is_ok());

        let nested_config = nested.join(".cargo");
        fs::create_dir(&nested_config).unwrap();
        fs::write(
            nested_config.join("config.toml"),
            b"# unreviewed nested configuration",
        )
        .unwrap();
        assert!(audit_invocation_paths(&source, &scratch, &[manifest]).is_err());
        fs::remove_dir_all(nested_config).unwrap();
        fs::write(
            home.join("config.toml"),
            b"# unreviewed Cargo-home configuration",
        )
        .unwrap();
        assert!(audit_cargo_home(&source, &home).is_err());
    }
}
