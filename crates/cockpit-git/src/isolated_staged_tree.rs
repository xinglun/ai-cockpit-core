use super::{
    BoundedGitOutput, GitError, GitRepository, GitTopology, OBSERVATION_DEADLINE,
    StagedRegularFileReview, bounded_process_output_with_timeout,
    local_candidate::canonical_tree_index_digest, valid_commit_oid, with_read_only_observation,
};
use std::{
    fs,
    path::Path,
    process::Command,
    time::{Duration, Instant},
};

const OUTPUT_LIMIT: usize = 2 * 1024 * 1024;
const COMMAND_LIMIT: Duration = Duration::from_secs(15);
const NULL_CONFIG: &str = if cfg!(windows) { "NUL" } else { "/dev/null" };

pub struct IsolatedStagedTree {
    object_store: tempfile::TempDir,
    source_layout: GitTopology,
    parent_oid: String,
    tree_oid: String,
}

impl IsolatedStagedTree {
    pub fn object_store(&self) -> &Path {
        self.object_store.path()
    }

    pub(super) fn source_layout(&self) -> &GitTopology {
        &self.source_layout
    }

    pub fn parent_oid(&self) -> &str {
        &self.parent_oid
    }

    pub fn tree_oid(&self) -> &str {
        &self.tree_oid
    }
}

impl GitRepository {
    pub fn materialize_isolated_staged_regular_tree(
        &self,
        path: &str,
        max_bytes: usize,
        expected: &StagedRegularFileReview,
    ) -> Result<IsolatedStagedTree, GitError> {
        with_read_only_observation(|| {
            let still_matches = || {
                self.read_exact_staged_regular_file(path, max_bytes)
                    .map(|observed| observed.as_ref() == Some(expected))
            };
            if !still_matches()? {
                return Err(tree_unverified());
            }

            let layout = self.topology()?;
            let source_objects = layout.common_dir.join("objects");
            let alternate = alternate_record(&source_objects)?;
            let object_store = tempfile::tempdir().map_err(|_| tree_unverified())?;
            let repo = object_store.path();
            let object_format = match expected.head_oid.len() {
                40 => "--object-format=sha1",
                64 => "--object-format=sha256",
                _ => return Err(tree_unverified()),
            };
            private_git(
                repo,
                &["init", "-q", "--bare", "--template=", object_format],
            )?;
            fs::write(repo.join("objects/info/alternates"), alternate)
                .map_err(|_| tree_unverified())?;

            let parent = &expected.head_oid;
            private_git(repo, &["read-tree", parent])?;
            let cache_entry = format!("100644,{},{}", expected.blob_oid, path);
            private_git(
                repo,
                &["update-index", "--add", "--cacheinfo", &cache_entry],
            )?;
            let tree = private_git(repo, &["write-tree"])?;
            let tree = std::str::from_utf8(&tree.stdout)
                .map_err(|_| tree_unverified())?
                .trim();
            if !valid_commit_oid(tree) || tree.len() != parent.len() {
                return Err(tree_unverified());
            }

            let listing = private_git(repo, &["ls-tree", "--full-tree", "-r", "-z", tree])?;
            let actual_digest = canonical_tree_index_digest(&listing.stdout)?;
            let delta = private_git(
                repo,
                &[
                    "diff-tree",
                    "--no-commit-id",
                    "--name-only",
                    "--no-renames",
                    "--ignore-submodules=none",
                    "-r",
                    "-z",
                    parent,
                    tree,
                    "--",
                ],
            )?;
            let single_exact_delta = delta.stdout.strip_suffix(&[0]) == Some(path.as_bytes());
            if !exact_private_tree_returned!(
                actual_digest == expected.index_digest,
                single_exact_delta,
                still_matches()?
            ) {
                return Err(tree_unverified());
            }
            Ok(IsolatedStagedTree {
                object_store,
                source_layout: layout,
                parent_oid: parent.to_owned(),
                tree_oid: tree.to_owned(),
            })
        })
    }
}

mod selection_rule;
use selection_rule::exact_private_tree_returned;

fn alternate_record(path: &Path) -> Result<String, GitError> {
    let raw = path.to_str().ok_or_else(tree_unverified)?;
    if !path.is_absolute() || raw.bytes().any(|byte| matches!(byte, 0 | b'\r' | b'\n')) {
        return Err(tree_unverified());
    }
    if cfg!(windows) {
        let normalized = raw.replace('\\', "/");
        if let Some(unc) = normalized.strip_prefix("//?/UNC/") {
            return Ok(format!("//{unc}\n"));
        }
        return Ok(format!(
            "{}\n",
            normalized.strip_prefix("//?/").unwrap_or(&normalized)
        ));
    }
    Ok(format!("{raw}\n"))
}

pub(super) fn private_git_command(repo: &Path, args: &[&str]) -> Command {
    let mut command = Command::new("git");
    for (key, _) in std::env::vars_os() {
        if key
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("GIT_")
        {
            command.env_remove(key);
        }
    }
    command
        .current_dir(repo)
        .args(["--no-replace-objects", "-c", "core.fsmonitor=false"])
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", NULL_CONFIG)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_ALLOW_PROTOCOL", "")
        .env("GIT_OPTIONAL_LOCKS", "0");
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    command
}

pub(super) fn private_git(repo: &Path, args: &[&str]) -> Result<BoundedGitOutput, GitError> {
    let command = private_git_command(repo, args);
    let bounded = OBSERVATION_DEADLINE
        .get()
        .map_or(COMMAND_LIMIT, |deadline| {
            deadline
                .saturating_duration_since(Instant::now())
                .min(COMMAND_LIMIT)
        });
    if bounded.is_zero() {
        return Err(GitError::CommandTimeout { timeout_ms: 0 });
    }
    let output = bounded_process_output_with_timeout(command, OUTPUT_LIMIT, bounded)?;
    if !output.success {
        return Err(tree_unverified());
    }
    Ok(output)
}

fn tree_unverified() -> GitError {
    GitError::Command("could not verify exact staged tree in isolated object storage".into())
}
