use super::{
    SourceSnapshot,
    source::{git, git_line},
};
use anyhow::{Context, Result, ensure};
use cockpit_core::Digest;
use cockpit_verification::committed_gate_manifest::REGISTERED_GATE_PATH;
#[cfg(unix)]
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::{
    fs,
    path::{Path, PathBuf},
    time::Instant,
};

pub(super) struct PreparedCheckout {
    owner: tempfile::TempDir,
    root: PathBuf,
    owner_identity: (u64, u64),
    root_identity: (u64, u64),
    config: Digest,
}

fn private_directory(path: &Path) -> Result<(u64, u64)> {
    #[cfg(unix)]
    {
        let metadata = fs::symlink_metadata(path)?;
        ensure!(
            path.is_absolute()
                && path.canonicalize()? == path
                && metadata.is_dir()
                && metadata.mode() & 0o7777 == 0o700
                && metadata.uid() == rustix::process::geteuid().as_raw(),
            "source-role checkout is not private to the approved owner"
        );
        Ok((metadata.dev(), metadata.ino()))
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        anyhow::bail!("source-role checkout requires its enrolled Unix owner")
    }
}

fn owned_config(root: &Path) -> Result<Digest> {
    let git_dir = root.join(".git");
    ensure!(
        git_dir.canonicalize()? == git_dir && fs::symlink_metadata(&git_dir)?.is_dir(),
        "source-role needs an independent repository, not a linked checkout"
    );
    for path in [
        "objects/info/alternates",
        "objects/info/http-alternates",
        "config.worktree",
        "commondir",
    ] {
        ensure!(
            fs::symlink_metadata(git_dir.join(path))
                .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound),
            "source-role checkout has a foreign Git object or config source"
        );
    }
    let config = git_dir.join("config");
    let metadata = fs::symlink_metadata(&config)?;
    ensure!(
        config.canonicalize()? == config && metadata.is_file() && metadata.len() <= 4096,
        "source-role check has an unbounded or redirected Git configuration"
    );
    Ok(Digest::sha256_bytes(&fs::read(config)?))
}

impl PreparedCheckout {
    pub(super) fn prepare(
        primary: &Path,
        scratch: &Path,
        base: &str,
        expected: &SourceSnapshot,
        deadline: Instant,
    ) -> Result<Self> {
        #[cfg(unix)]
        let owner = tempfile::Builder::new()
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir_in(scratch)?;
        #[cfg(not(unix))]
        let owner = tempfile::tempdir_in(scratch)?;
        let owner_identity = private_directory(owner.path())?;
        let root = owner.path().join("source-role");
        let path = |value: &Path| {
            value
                .to_str()
                .map(str::to_owned)
                .context("source-role checkout path must be UTF-8")
        };
        let primary = path(primary)?;
        let destination = path(&root)?;
        git(
            owner.path(),
            &[
                "-c",
                "protocol.allow=never",
                "-c",
                "protocol.file.allow=always",
                "clone",
                "--quiet",
                "--local",
                "--no-hardlinks",
                "--no-checkout",
                "--no-tags",
                "--reject-shallow",
                "--template=",
                "--",
                &primary,
                &destination,
            ],
            deadline,
        )?;
        #[cfg(unix)]
        fs::set_permissions(&root, fs::Permissions::from_mode(0o700))?;
        let root_identity = private_directory(&root)?;
        owned_config(&root)?;
        git(&root, &["remote", "remove", "origin"], deadline)?;
        git(
            &root,
            &[
                "-c",
                "core.hooksPath=/dev/null",
                "-c",
                "core.fsmonitor=false",
                "checkout",
                "--quiet",
                "--detach",
                &expected.candidate,
            ],
            deadline,
        )?;
        let config = owned_config(&root)?;
        let result = Self {
            owner,
            root,
            owner_identity,
            root_identity,
            config,
        };
        result.verify(base, expected, deadline)?;
        Ok(result)
    }

    pub(super) fn root(&self) -> &Path {
        &self.root
    }

    pub(super) fn verify(
        &self,
        base: &str,
        expected: &SourceSnapshot,
        deadline: Instant,
    ) -> Result<()> {
        ensure!(
            private_directory(self.owner.path())? == self.owner_identity
                && private_directory(&self.root)? == self.root_identity
                && owned_config(&self.root)? == self.config,
            "source-role directory, ownership, permission or Git config changed"
        );
        let exact = |args: &[&str], value: &str| -> Result<bool> {
            Ok(git_line(&self.root, args, deadline)? == value)
        };
        ensure!(
            exact(&["rev-parse", "--abbrev-ref", "HEAD"], "HEAD")?
                && exact(
                    &["rev-parse", "--verify", "HEAD^{commit}"],
                    &expected.candidate
                )?
                && exact(&["rev-parse", "--verify", "HEAD^{tree}"], &expected.tree)?
                && git(
                    &self.root,
                    &["merge-base", "--is-ancestor", base, &expected.candidate],
                    deadline
                )?
                .is_empty()
                && git(
                    &self.root,
                    &[
                        "-c",
                        "core.fsmonitor=false",
                        "status",
                        "--porcelain=v1",
                        "-z",
                        "--untracked-files=all",
                        "--ignored",
                        "--ignore-submodules=none"
                    ],
                    deadline
                )?
                .is_empty(),
            "source-role checkout is not the clean authorized exact candidate"
        );
        for (rel, bytes) in [
            (REGISTERED_GATE_PATH, expected.manifest.as_slice()),
            ("Cargo.lock", expected.lock.as_slice()),
        ] {
            let file = self.root.join(rel);
            let metadata = fs::symlink_metadata(&file)?;
            ensure!(
                file.canonicalize()? == file
                    && metadata.is_file()
                    && metadata.len() == u64::try_from(bytes.len())?
                    && fs::read(file)? == bytes,
                "source-role candidate registry or lock bytes changed"
            );
        }
        ensure!(
            fs::symlink_metadata(self.root.join("cargo-metadata.json"))
                .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound),
            "source-role checkout contains a metadata substitute"
        );
        Ok(())
    }
}
#[cfg(all(test, unix))]
#[test]
fn prepared_source_role_binds_exact_clean_candidate_and_refuses_input_changes() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path().canonicalize().unwrap();
    let primary = root.join("primary");
    let scratch = root.join("scratch");
    fs::create_dir(&primary).unwrap();
    fs::create_dir(&scratch).unwrap();
    let deadline = Instant::now() + std::time::Duration::from_secs(15);
    git(&primary, &["init", "-q", "--template="], deadline).unwrap();
    fs::create_dir_all(primary.join("tests/ci")).unwrap();
    fs::write(primary.join(REGISTERED_GATE_PATH), b"fixed manifest bytes").unwrap();
    fs::write(primary.join("Cargo.lock"), b"fixed lock").unwrap();
    fs::write(primary.join(".gitignore"), b"/ignored\n").unwrap();
    let commit = |message| {
        git(&primary, &["add", "--all"], deadline).unwrap();
        git(
            &primary,
            &[
                "-c",
                "user.name=fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "--quiet",
                "-m",
                message,
            ],
            deadline,
        )
        .unwrap();
        git_line(&primary, &["rev-parse", "HEAD"], deadline).unwrap()
    };
    let base = commit("base");
    fs::write(primary.join("candidate"), b"candidate contents").unwrap();
    let head = commit("candidate");
    let initial = SourceSnapshot {
        manifest: b"fixed manifest bytes".to_vec(),
        lock: b"fixed lock".to_vec(),
        candidate: head,
        tree: git_line(&primary, &["rev-parse", "HEAD^{tree}"], deadline).unwrap(),
        controller: String::new(),
        workflow_blob: String::new(),
    };
    let prepared =
        PreparedCheckout::prepare(&primary, &scratch, &base, &initial, deadline).unwrap();
    assert!(prepared.root().starts_with(&scratch));
    assert!(prepared.verify(&base, &initial, deadline).is_ok());
    assert!(
        prepared
            .verify(&"b".repeat(40), &initial, deadline)
            .is_err()
    );
    fs::write(prepared.root().join("ignored"), b"fixture").unwrap();
    assert!(prepared.verify(&base, &initial, deadline).is_err());
    fs::remove_file(prepared.root().join("ignored")).unwrap();
    assert!(prepared.verify(&base, &initial, deadline).is_ok());
    for location in [prepared.owner.path(), prepared.root()] {
        fs::set_permissions(location, fs::Permissions::from_mode(0o775)).unwrap();
        let error = prepared.verify(&base, &initial, deadline).unwrap_err();
        assert_eq!(
            error.to_string(),
            "source-role checkout is not private to the approved owner"
        );
        fs::set_permissions(location, fs::Permissions::from_mode(0o700)).unwrap();
        assert!(prepared.verify(&base, &initial, deadline).is_ok());
    }
    assert!(!primary.join("ignored").exists());
}
