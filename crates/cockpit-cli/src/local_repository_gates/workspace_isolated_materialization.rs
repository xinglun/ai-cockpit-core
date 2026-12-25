use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};

#[path = "workspace_isolated_materialization_core.rs"]
mod core;
use self::core::*;

#[path = "../../tests/support/isolated_executable_copy.rs"]
mod isolated_executable_copy;

pub(super) fn copy_verified_tool(
    source: &Path,
    dest: &Path,
    digest: &str,
    deadline: Instant,
) -> Result<()> {
    const MAX: u64 = 64 * 1024 * 1024;
    remaining(deadline)?;
    let meta = fs::symlink_metadata(source)?;
    ensure!(meta.is_file() && meta.len() <= MAX, "invalid tool source");
    let mut bytes = Vec::new();
    File::open(source)?.take(MAX + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 == meta.len(),
        "tool changed while reading"
    );
    ensure!(
        format!("{:x}", Sha256::digest(&bytes)) == digest,
        "tool digest mismatch"
    );
    remaining(deadline)?;
    let parent = dest.parent().context("missing tool destination parent")?;
    let temp = tempfile::tempdir_in(parent)?;
    let staged = temp.path().join("tool");
    isolated_executable_copy::copy(source, &staged, remaining(deadline)?)?;
    ensure!(fs::read(&staged)? == bytes, "copied tool digest mismatch");
    fs::set_permissions(&staged, meta.permissions())?;
    remaining(deadline)?;
    fs::hard_link(&staged, dest)?;
    Ok(())
}

#[test]
fn makes_one_exact_independent_checkout_and_refuses_dirty_or_expired_inputs() {
    let fixture = tempfile::tempdir().unwrap();
    let source = fixture.path();
    let deadline = Instant::now() + Duration::from_secs(20);
    git(
        source,
        &["init", "--template=", "--object-format=sha1"],
        deadline,
    )
    .unwrap();
    fs::write(source.join("README.md"), "test source").unwrap();
    git(source, &["add", "README.md"], deadline).unwrap();
    git(
        source,
        &[
            "-c",
            "user.name=fixture",
            "-c",
            "user.email=test@example.invalid",
            "commit",
            "-m",
            "fixture",
        ],
        deadline,
    )
    .unwrap();
    let revision = git(source, &["rev-parse", "HEAD"], deadline).unwrap();
    let workspace = PrivateWorkspace::materialize(source, &revision, deadline).unwrap();
    let stage = workspace.lease.path().to_owned();
    assert_ne!(workspace.source.join(".git"), source.join(".git"));
    assert_ne!(workspace.target, workspace.cargo);
    assert_ne!(workspace.cargo, workspace.capture);
    let tool = workspace.capture.join("tool");
    let output = workspace.target.join("tool");
    fs::write(&tool, b"fixture tool").unwrap();
    assert!(copy_verified_tool(&tool, &output, &"1".repeat(64), deadline).is_err());
    assert!(!output.exists());
    let digest = format!("{:x}", Sha256::digest(b"fixture tool"));
    copy_verified_tool(&tool, &output, &digest, deadline).unwrap();
    assert_eq!(fs::read(output).unwrap(), b"fixture tool");
    fs::write(workspace.source.join("README.md"), "changed clone").unwrap();
    assert!(workspace.verify_identity(deadline).is_err());
    workspace.cleanup().unwrap();
    assert!(!stage.exists());
    assert!(PrivateWorkspace::materialize(source, &revision, Instant::now()).is_err());
    fs::write(source.join("README.md"), "changed original").unwrap();
    assert!(PrivateWorkspace::materialize(source, &revision, deadline).is_err());
}

#[path = "workspace_isolated_materialization/fork_join.rs"]
pub(super) mod fork_join;
