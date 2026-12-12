use anyhow::{Context, Result, ensure};
use cockpit_git::{GitRepository, MAX_BOUNDED_GIT_OUTPUT_BYTES, with_observation_deadline};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};

pub(super) struct PrivateWorkspace {
    pub(super) lease: tempfile::TempDir,
    pub(super) source: PathBuf,
    pub(super) target: PathBuf,
    pub(super) cargo: PathBuf,
    pub(super) capture: PathBuf,
    pub(super) exact_revision: String,
    pub(super) exact_tree: String,
}

impl PrivateWorkspace {
    #[cfg(test)]
    pub(super) fn materialize(
        source: &Path,
        exact_revision: &str,
        deadline: Instant,
    ) -> Result<Self> {
        Self::materialize_history(source, exact_revision, deadline, false)
    }

    #[cfg(test)]
    pub(super) fn materialize_history(
        source: &Path,
        exact_revision: &str,
        deadline: Instant,
        full_history: bool,
    ) -> Result<Self> {
        Self::materialize_with_options(source, exact_revision, deadline, full_history, false)
    }

    pub(super) fn materialize_with_options(
        source: &Path,
        exact_revision: &str,
        deadline: Instant,
        full_history: bool,
        owned_linux_stage: bool,
    ) -> Result<Self> {
        ensure!(
            matches!(exact_revision.len(), 40 | 64)
                && exact_revision
                    .bytes()
                    .all(|value| value.is_ascii_hexdigit()),
            "invalid tested revision"
        );
        remaining(deadline)?;
        let source = source.canonicalize()?;
        let exact_tree = clean_tree(&source, exact_revision, deadline)?;
        let lease = if owned_linux_stage {
            let mut builder = tempfile::Builder::new();
            builder.prefix("cockpit-owned-ordinary-lane-");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                builder.permissions(fs::Permissions::from_mode(0o700));
            }
            builder.tempdir_in("/tmp")?
        } else {
            tempfile::tempdir()?
        };
        let root = lease.path().canonicalize()?;
        let clone = root.join("source");
        let target = root.join("target");
        let cargo = root.join("cargo");
        let capture = root.join("capture");
        for directory in [&clone, &target, &cargo, &capture] {
            fs::create_dir(directory)?;
        }
        git(
            &clone,
            &[
                "init",
                "--quiet",
                "--template=",
                if exact_revision.len() == 40 {
                    "--object-format=sha1"
                } else {
                    "--object-format=sha256"
                },
            ],
            deadline,
        )?;
        let mut fetch = vec!["-c", "protocol.file.allow=always", "fetch"];
        if !full_history {
            fetch.push("--depth=1");
        } else {
            ensure!(
                git(&source, &["rev-parse", "--is-shallow-repository"], deadline)? == "false",
                "full-history materialization cannot start from a shallow checkout"
            );
        }
        fetch.extend([
            "--no-tags",
            "--no-recurse-submodules",
            "--",
            source.to_str().context("source path encoding")?,
            exact_revision,
        ]);
        git(&clone, &fetch, deadline)?;
        git(
            &clone,
            &["checkout", "--quiet", "--detach", exact_revision],
            deadline,
        )?;
        ensure!(
            clean_tree(&source, exact_revision, deadline)? == exact_tree,
            "source changed during isolation"
        );
        let workspace = Self {
            lease,
            source: clone,
            target,
            cargo,
            capture,
            exact_revision: exact_revision.into(),
            exact_tree,
        };
        workspace.verify_identity(deadline)?;
        if full_history {
            ensure!(
                git(
                    &workspace.source,
                    &["rev-parse", "--is-shallow-repository"],
                    deadline
                )? == "false",
                "full-history workspace unexpectedly became shallow"
            );
        }
        Ok(workspace)
    }

    pub(super) fn verify_identity(&self, deadline: Instant) -> Result<()> {
        remaining(deadline)?;
        ensure!(
            self.source.join(".git").canonicalize()? == self.source.join(".git")
                && !self.source.join(".git/commondir").exists()
                && !self.source.join(".git/objects/info/alternates").exists(),
            "workspace uses shared Git metadata"
        );
        ensure!(
            clean_tree(&self.source, &self.exact_revision, deadline)? == self.exact_tree,
            "isolated workspace tree changed"
        );
        remaining(deadline)?;
        Ok(())
    }

    pub(super) fn cleanup(self) -> Result<()> {
        self.lease.close().context("remove isolated workspace")
    }
}

pub(super) fn remaining(deadline: Instant) -> Result<Duration> {
    let remaining = deadline.saturating_duration_since(Instant::now());
    ensure!(
        !remaining.is_zero(),
        "workspace preparation deadline expired"
    );
    Ok(remaining)
}

fn clean_tree(source: &Path, revision: &str, deadline: Instant) -> Result<String> {
    remaining(deadline)?;
    with_observation_deadline(deadline, || {
        let git = GitRepository::discover(source)?;
        let snapshot = git.source_snapshot_bounded(MAX_BOUNDED_GIT_OUTPUT_BYTES)?;
        ensure!(
            snapshot.head.as_deref() == Some(revision) && snapshot.changed_paths.is_empty(),
            "workspace is not a clean exact checkout"
        );
        Ok(snapshot.tree_digest)
    })
}

pub(super) fn git(root: &Path, arguments: &[&str], deadline: Instant) -> Result<String> {
    let mut command = Command::new("git");
    if let Some(path) = std::env::var_os("PATH") {
        command.env_clear().env("PATH", path);
    } else {
        command.env_clear();
    }
    command
        .current_dir(root)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_TERMINAL_PROMPT", "0")
        .arg("--no-replace-objects")
        .args(arguments);
    let result =
        cockpit_agent::run_bounded_probe(command, remaining(deadline)?, 16 * 1024, 64 * 1024)
            .map_err(|error| anyhow::anyhow!("isolated Git command failed: {error}"))?;
    ensure!(
        result.status.success(),
        "isolated Git command failed: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    Ok(String::from_utf8(result.stdout)?.trim().to_owned())
}

#[cfg(test)]
pub(super) fn fixture_source() -> (tempfile::TempDir, String) {
    let source = tempfile::tempdir().unwrap();
    let deadline = Instant::now() + Duration::from_secs(15);
    git(
        source.path(),
        &["init", "--template=", "--object-format=sha1"],
        deadline,
    )
    .unwrap();
    fs::write(source.path().join("README.md"), "exact fixture").unwrap();
    git(source.path(), &["add", "README.md"], deadline).unwrap();
    git(
        source.path(),
        &[
            "-c",
            "user.name=fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-m",
            "fixture",
        ],
        deadline,
    )
    .unwrap();
    let revision = git(source.path(), &["rev-parse", "HEAD"], deadline).unwrap();
    (source, revision)
}
