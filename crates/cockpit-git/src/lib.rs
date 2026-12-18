mod committed_file_sizes;
mod configured_ssh_target;
pub use committed_file_sizes::CommittedFileSizeInventory;
pub use configured_ssh_target::CanonicalSshTarget;
mod exact_blob_batch;
#[cfg(test)]
mod governance_ref_cas;
pub use exact_blob_batch::{
    MAX_EXACT_BLOB_BATCH_BYTES, MAX_EXACT_BLOB_BATCH_OBJECTS, MAX_EXACT_BLOB_BYTES,
    read_exact_blobs_bounded, read_verified_exact_blob_with_git,
};
mod local_candidate;
mod local_transport;
pub use local_candidate::*;
#[cfg(windows)]
pub use local_transport::canonical_windows_git_operand;
mod staged_review;
pub use staged_review::StagedRegularFileReview;
mod isolated_staged_tree;
pub use isolated_staged_tree::IsolatedStagedTree;
mod isolated_tree_snapshot;
pub use isolated_tree_snapshot::IsolatedExecutionSnapshot;
mod private_tested_revision;
pub use private_tested_revision::{
    ImportedFinalCommit, LocalOrdinaryGitSend, PrivateTestedRevision,
};

mod bounded_process;
use bounded_process::*;
mod profile_inventory;
mod remote_branch_file;
mod remote_ref_observation;
mod topology_path_pair;
mod topology_path_pair_rule;
pub use profile_inventory::{ProfileInventory, TrackedProfileEntry};
pub use remote_branch_file::{
    RemoteBranchFile, RemoteBranchFileInvalid, RemoteBranchFileUnavailable,
};
pub use remote_ref_observation::{RemoteBranchObservation, RemoteBranchUnknown};

use serde::{Deserialize, Serialize};
use sha2::{Digest as ShaDigest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::io::{Read, Write};
#[cfg(unix)]
use std::os::fd::AsRawFd;
use std::path::PathBuf;
use std::path::{Component, Path};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, SyncSender};
use std::thread;
use std::time::{Duration, Instant, UNIX_EPOCH};
use thiserror::Error;

pub const MAX_CHANGE_TEXT_BYTES: usize = 262_144;
pub const MAX_BOUNDED_GIT_OUTPUT_BYTES: usize = 64 * 1024 * 1024;
const PATH_INTRODUCTION_TIMEOUT: Duration = Duration::from_secs(10);
const PATH_INTRODUCTION_OUTPUT_LIMIT: usize = 1024 * 1024;
const PATH_INTRODUCTION_HISTORY_LIMIT: usize = 4096;
const PATH_INTRODUCTION_BLOB_LIMIT: usize = 1024 * 1024;
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IncrementalMerkle {
    entries: BTreeMap<String, ContentIdentityEntry>,
    root_digest: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ContentIdentityEntry {
    size: u64,
    modified_ns: u128,
    digest: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MerkleRefresh {
    pub root_digest: String,
    pub files_read: usize,
    pub files_hashed: usize,
    pub files_reused: usize,
}

#[derive(Debug, Error)]
pub enum ContentIdentityError {
    #[error("content identity path must be relative: {0}")]
    AbsolutePath(PathBuf),
    #[error("content identity path escapes repository: {0}")]
    PathEscape(PathBuf),
    #[error("content identity path is not a regular file: {0}")]
    NotAFile(PathBuf),
    #[error("failed to inspect content identity path {path}: {source}")]
    Metadata {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("failed to read content identity path {path}: {source}")]
    Read {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("content identity path changed while being read: {0}")]
    ChangedDuringRead(PathBuf),
    #[error("content identity timestamp is before Unix epoch: {0}")]
    InvalidTimestamp(PathBuf),
}

impl IncrementalMerkle {
    pub fn refresh<I, P>(
        &mut self,
        root: &Path,
        paths: I,
    ) -> Result<MerkleRefresh, ContentIdentityError>
    where
        I: IntoIterator<Item = P>,
        P: AsRef<Path>,
    {
        let mut normalized = BTreeSet::new();
        for path in paths {
            normalized.insert(normalize_identity_path(path.as_ref())?);
        }
        let old_paths = self.entries.keys().cloned().collect::<BTreeSet<_>>();
        for removed in old_paths.difference(&normalized) {
            self.entries.remove(removed);
        }
        let mut files_read = 0;
        let mut files_hashed = 0;
        let files_reused = 0;
        for relative in normalized {
            let path = root.join(&relative);
            let metadata = match std::fs::symlink_metadata(&path) {
                Ok(metadata) => metadata,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    self.entries.remove(&relative);
                    continue;
                }
                Err(source) => {
                    return Err(ContentIdentityError::Metadata { path, source });
                }
            };
            if !metadata.is_file() {
                return Err(ContentIdentityError::NotAFile(path));
            }
            let before = file_observation(&path, metadata)?;
            let (bytes, after) = read_stable_file(&path, before)?;
            files_read += 1;
            files_hashed += 1;
            self.entries.insert(
                relative,
                ContentIdentityEntry {
                    size: after.size,
                    modified_ns: after.modified_ns,
                    digest: digest(&bytes),
                },
            );
        }
        self.root_digest = merkle_root(&self.entries);
        Ok(MerkleRefresh {
            root_digest: self.root_digest.clone(),
            files_read,
            files_hashed,
            files_reused,
        })
    }

    pub fn root_digest(&self) -> Option<&str> {
        (!self.root_digest.is_empty()).then_some(self.root_digest.as_str())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FileObservation {
    size: u64,
    modified_ns: u128,
}

fn file_observation(
    path: &Path,
    metadata: std::fs::Metadata,
) -> Result<FileObservation, ContentIdentityError> {
    let modified_ns = metadata
        .modified()
        .map_err(|source| ContentIdentityError::Metadata {
            path: path.to_path_buf(),
            source,
        })?
        .duration_since(UNIX_EPOCH)
        .map_err(|_| ContentIdentityError::InvalidTimestamp(path.to_path_buf()))?
        .as_nanos();
    Ok(FileObservation {
        size: metadata.len(),
        modified_ns,
    })
}

fn read_stable_file(
    path: &Path,
    before: FileObservation,
) -> Result<(Vec<u8>, FileObservation), ContentIdentityError> {
    read_stable_file_with(path, before, |path| std::fs::read(path))
}

fn read_stable_file_with<F>(
    path: &Path,
    before: FileObservation,
    read: F,
) -> Result<(Vec<u8>, FileObservation), ContentIdentityError>
where
    F: FnOnce(&Path) -> std::io::Result<Vec<u8>>,
{
    let bytes = read(path).map_err(|source| ContentIdentityError::Read {
        path: path.to_path_buf(),
        source,
    })?;
    let after_metadata = std::fs::symlink_metadata(path)
        .map_err(|_| ContentIdentityError::ChangedDuringRead(path.to_path_buf()))?;
    if !after_metadata.is_file() {
        return Err(ContentIdentityError::ChangedDuringRead(path.to_path_buf()));
    }
    let after = file_observation(path, after_metadata)
        .map_err(|_| ContentIdentityError::ChangedDuringRead(path.to_path_buf()))?;
    if before != after {
        return Err(ContentIdentityError::ChangedDuringRead(path.to_path_buf()));
    }
    Ok((bytes, after))
}

#[cfg(test)]
mod incremental_merkle_tests {
    use super::{ContentIdentityError, file_observation, read_stable_file_with};
    use std::fs;

    #[test]
    fn stable_read_rejects_detectable_change_during_read() {
        let root = tempfile::tempdir().expect("tempdir");
        let path = root.path().join("changing.txt");
        fs::write(&path, "before\n").expect("initial content");
        let before = file_observation(
            &path,
            fs::symlink_metadata(&path).expect("initial metadata"),
        )
        .expect("initial observation");

        let result = read_stable_file_with(&path, before, |path| {
            fs::write(path, "after\n").expect("change during read");
            Ok(b"before\n".to_vec())
        });
        assert!(matches!(
            result,
            Err(ContentIdentityError::ChangedDuringRead(changed)) if changed == path
        ));
    }
}

fn normalize_identity_path(path: &Path) -> Result<String, ContentIdentityError> {
    if path.is_absolute() {
        return Err(ContentIdentityError::AbsolutePath(path.to_path_buf()));
    }
    let mut components = Vec::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::Normal(value) => components.push(value.to_string_lossy().into_owned()),
            Component::ParentDir => {
                if components.pop().is_none() {
                    return Err(ContentIdentityError::PathEscape(path.to_path_buf()));
                }
            }
            Component::RootDir | Component::Prefix(_) => {
                return Err(ContentIdentityError::AbsolutePath(path.to_path_buf()));
            }
        }
    }
    let normalized = components.join("/");
    if normalized.is_empty() {
        return Err(ContentIdentityError::PathEscape(path.to_path_buf()));
    }
    Ok(normalized)
}

fn merkle_root(entries: &BTreeMap<String, ContentIdentityEntry>) -> String {
    let mut hasher = Sha256::new();
    for (path, entry) in entries {
        hasher.update(path.as_bytes());
        hasher.update([0]);
        hasher.update(entry.digest.as_bytes());
        hasher.update([0]);
    }
    format!("sha256:{}", hex::encode(hasher.finalize()))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChangeKind {
    Added,
    Modified,
    Deleted,
    Renamed,
    Copied,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChangeContentState {
    Text,
    Binary,
    TooLarge,
    Deleted,
    Unavailable,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AddedLineOrigin {
    pub after_line: usize,
    pub hunk_index: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangeEvidence {
    pub path: String,
    pub kind: ChangeKind,
    pub added_lines: Vec<String>,
    pub added_line_origins: Vec<AddedLineOrigin>,
    pub removed_lines: Vec<String>,
    pub after_text: Option<String>,
    pub content_state: ChangeContentState,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepositorySnapshot {
    pub root: PathBuf,
    pub git_root: PathBuf,
    pub head: Option<String>,
    pub changed_paths: Vec<String>,
    #[serde(skip, default)]
    pub change_evidence: Vec<ChangeEvidence>,
    pub git_calls: usize,
    pub tree_digest: String,
    pub diff_digest: String,
    pub dependency_fingerprint: String,
    pub files_read: usize,
    pub files_hashed: usize,
    #[serde(skip, default)]
    pub bytes_read: u64,
    #[serde(skip, default)]
    pub bytes_hashed: u64,
    #[serde(skip, default)]
    pub source_tree_digest: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScopePathObservation {
    pub base: String,
    pub head: String,
    pub committed_paths: Vec<String>,
    pub working_paths: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoundedSourceSnapshot {
    pub head: Option<String>,
    pub changed_paths: Vec<String>,
    pub tree_digest: String,
    pub source_tree_digest: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoundedGitOutput {
    pub success: bool,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    exit_code: Option<i32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PathIntroduction {
    pub revision: String,
    pub blob_oid: String,
    pub bytes: Vec<u8>,
}

pub struct GitRepository {
    root: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GitTopologyKind {
    PrimaryWorktree,
    LinkedWorktree,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GitTopologyCompatibility {
    SharedCommonDirectory,
    UnsupportedIndependentClone,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitTopology {
    pub repository_root: PathBuf,
    pub git_dir: PathBuf,
    pub common_dir: PathBuf,
    pub worktree_path: PathBuf,
    pub branch: Option<String>,
    pub head: Option<String>,
    pub kind: GitTopologyKind,
}

impl GitTopology {
    pub fn compatibility_with(&self, other: &Self) -> GitTopologyCompatibility {
        if self.common_dir == other.common_dir {
            GitTopologyCompatibility::SharedCommonDirectory
        } else {
            GitTopologyCompatibility::UnsupportedIndependentClone
        }
    }
}

#[derive(Debug, Error)]
pub enum GitError {
    #[error("path is not a git repository: {0}")]
    NotRepository(PathBuf),
    #[error("git command failed: {0}")]
    Command(String),
    #[error("git output was not valid UTF-8")]
    InvalidUtf8,
    #[error("git output exceeded the bounded limit of {limit} bytes")]
    OutputLimitExceeded { limit: usize },
    #[error(
        "git output pipes did not close within {timeout_ms}ms after termination; descendant cleanup could not be confirmed"
    )]
    OutputPipeCloseTimeout { timeout_ms: u64 },
    #[error("git command exceeded its bounded deadline of {timeout_ms}ms")]
    CommandTimeout { timeout_ms: u64 },
    #[error("Git revision must be a full 40- or 64-digit object ID: {0}")]
    InvalidRevision(String),
    #[error("Git path must be one literal repository-relative path: {0}")]
    InvalidLiteralPath(String),
    #[error("requested Git HEAD {requested} does not match current HEAD {current}")]
    HeadChanged { requested: String, current: String },
    #[error("cannot prove a first path introduction from shallow Git history")]
    ShallowHistory,
    #[error("path has no committed introduction in the requested history: {0}")]
    PathNotIntroduced(String),
    #[error("path introduction history has {count} entries; the bounded limit is {limit}")]
    HistoryEntryLimitExceeded { count: usize, limit: usize },
    #[error("path has {count} add commits and no unique immutable first introduction")]
    AmbiguousPathIntroduction { count: usize },
    #[error("Git path introduction tree entry is missing or malformed: {0}")]
    InvalidPathIntroductionTree(String),
    #[error("Git path introduction revision is not an ancestor of the requested HEAD")]
    IntroductionNotAncestor,
    #[error("git topology path could not be resolved: {0}")]
    InvalidTopology(PathBuf),
}

std::thread_local! {
    static READ_ONLY_OBSERVATION: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static OBSERVATION_DEADLINE: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) };
}

pub fn with_read_only_observation<T>(operation: impl FnOnce() -> T) -> T {
    struct RestoreMode(bool);
    impl Drop for RestoreMode {
        fn drop(&mut self) {
            READ_ONLY_OBSERVATION.set(self.0);
        }
    }
    let _restore = RestoreMode(READ_ONLY_OBSERVATION.replace(true));
    operation()
}

mod observation_budget_rule;

pub fn with_observation_deadline<T>(deadline: Instant, operation: impl FnOnce() -> T) -> T {
    struct RestoreDeadline(Option<Instant>);
    impl Drop for RestoreDeadline {
        fn drop(&mut self) {
            OBSERVATION_DEADLINE.set(self.0);
        }
    }
    let inherited = OBSERVATION_DEADLINE.get();
    let deadline = inherited.map_or(deadline, |prior| prior.min(deadline));
    let _restore = RestoreDeadline(OBSERVATION_DEADLINE.replace(Some(deadline)));
    with_read_only_observation(operation)
}

pub fn inherited_observation_deadline() -> Option<Instant> {
    OBSERVATION_DEADLINE.get()
}

const SCOPED_GIT_OUTPUT_BYTES: usize = 16 * 1024 * 1024;

pub fn observation_output(mut command: Command) -> Result<BoundedGitOutput, GitError> {
    if let Some(deadline) = OBSERVATION_DEADLINE.get() {
        let remaining = deadline.saturating_duration_since(Instant::now());
        let may_spawn = observation_budget_rule::observation_may_spawn!(!remaining.is_zero());
        if !may_spawn {
            return Err(GitError::CommandTimeout { timeout_ms: 0 });
        }
        command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        return bounded_process_output_with_timeout(command, SCOPED_GIT_OUTPUT_BYTES, remaining);
    }
    let output = command
        .output()
        .map_err(|error| GitError::Command(error.to_string()))?;
    Ok(BoundedGitOutput {
        success: output.status.success(),
        stdout: output.stdout,
        stderr: output.stderr,
        exit_code: output.status.code(),
    })
}

pub fn observation_command() -> Command {
    let mut command = Command::new("git");
    if READ_ONLY_OBSERVATION.get() {
        command
            .env("GIT_OPTIONAL_LOCKS", "0")
            .env("GIT_NO_LAZY_FETCH", "1")
            .env("GIT_TERMINAL_PROMPT", "0")
            .args([
                "-c",
                "core.fsmonitor=false",
                "-c",
                "diff.autoRefreshIndex=false",
            ]);
    }
    command
}

fn append_observation_arguments<const N: usize>(command: &mut Command, args: [&str; N]) {
    if READ_ONLY_OBSERVATION.get()
        && let Some(diff_position) = args.iter().position(|arg| *arg == "diff")
    {
        command
            .args(&args[..=diff_position])
            .args(["--no-ext-diff", "--no-textconv"])
            .args(&args[diff_position + 1..]);
    } else {
        command.args(args);
    }
}

impl GitRepository {
    pub fn discover(path: impl Into<PathBuf>) -> Result<Self, GitError> {
        let requested = path.into();
        let mut command = observation_command();
        #[cfg(windows)]
        command.current_dir(&requested);
        #[cfg(not(windows))]
        command.args(["-C"]).arg(&requested);
        command.args(["rev-parse", "--show-toplevel"]);
        #[cfg(test)]
        topology_path_pair::note_test_query("discover");
        let output = observation_output(command)?;
        if !output.success {
            return Err(GitError::NotRepository(requested));
        }
        Ok(Self {
            root: PathBuf::from(String::from_utf8_lossy(&output.stdout).trim()),
        })
    }

    pub fn observe_worktree_common_dir(path: &Path) -> Result<PathBuf, GitError> {
        const MAX_COMMON_DIR_OUTPUT: usize = 64 * 1024;
        with_read_only_observation(|| {
            let mut command = observation_command();
            #[cfg(windows)]
            command.current_dir(path);
            #[cfg(not(windows))]
            command.arg("-C").arg(path);
            command
                .args(["rev-parse", "--is-inside-work-tree", "--git-common-dir"])
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            #[cfg(unix)]
            {
                use std::os::unix::process::CommandExt;
                command.process_group(0);
            }
            let output = match OBSERVATION_DEADLINE.get() {
                Some(deadline) => {
                    let remaining = deadline.saturating_duration_since(Instant::now());
                    if remaining.is_zero() {
                        return Err(GitError::CommandTimeout { timeout_ms: 0 });
                    }
                    bounded_process_output_with_timeout(command, MAX_COMMON_DIR_OUTPUT, remaining)?
                }
                None => bounded_process_output(command, MAX_COMMON_DIR_OUTPUT)?,
            };
            if !output.success {
                return Err(GitError::NotRepository(path.into()));
            }
            let observed =
                std::str::from_utf8(&output.stdout).map_err(|_| GitError::InvalidUtf8)?;
            let normal = observed
                .strip_prefix("true\n")
                .and_then(|rest| rest.strip_suffix('\n'));
            #[cfg(windows)]
            let normal = normal.or_else(|| observed.strip_prefix("true\r\n")?.strip_suffix("\r\n"));
            let common = normal.ok_or_else(|| GitError::NotRepository(path.into()))?;
            let reported = Path::new(common);
            if common.is_empty()
                || (!reported.is_absolute()
                    && (reported.has_root()
                        || matches!(
                            reported.components().next(),
                            Some(std::path::Component::Prefix(_))
                        )))
            {
                return Err(GitError::InvalidTopology(reported.into()));
            }
            let canonical = resolve_git_path(path, common)?;
            if !canonical.is_dir() {
                return Err(GitError::InvalidTopology(canonical));
            }
            Ok(canonical)
        })
    }

    pub fn matches_worktree_root(&self, expected: &std::path::Path) -> bool {
        #[cfg(windows)]
        {
            self.root
                .canonicalize()
                .ok()
                .zip(expected.canonicalize().ok())
                .is_some_and(|(git, requested)| git == requested)
        }
        #[cfg(not(windows))]
        {
            self.root == expected
        }
    }

    pub fn require_observation_without_project_helpers(&self) -> Result<(), GitError> {
        let diagnostic = std::env::var_os("COCKPIT_W_DECLARED_PLAN_PHASE").as_deref()
            == Some(std::ffi::OsStr::new("owned-synthetic-only"));
        let emit = |phase| {
            if diagnostic {
                eprintln!("cockpit_w_declared_plan_phase={phase}");
            }
        };
        let filters = self
            .output_bounded(
                [
                    "config",
                    "--includes",
                    "--name-only",
                    "--get-regexp",
                    r"^filter\..*\.(clean|smudge|process)$",
                ],
                65536,
            )
            .inspect_err(|_| emit("filter_capture_failed"))?;
        match filters.exit_code {
            Some(1) if filters.stdout.is_empty() && filters.stderr.is_empty() => {}
            Some(0) => {
                if diagnostic {
                    let scope = self.output_bounded(
                        [
                            "config",
                            "--includes",
                            "--show-scope",
                            "--name-only",
                            "--get-regexp",
                            r"^filter\..*\.(clean|smudge|process)$",
                        ],
                        65536,
                    );
                    let phase = scope
                        .ok()
                        .filter(|out| out.success && out.stderr.is_empty())
                        .and_then(|out| {
                            let mut scopes = BTreeSet::new();
                            for line in std::str::from_utf8(&out.stdout).ok()?.lines() {
                                match line.split_whitespace().next()? {
                                    scope @ ("system" | "global" | "local") => {
                                        scopes.insert(scope);
                                    }
                                    _ => return None,
                                }
                            }
                            Some(match scopes.into_iter().collect::<Vec<_>>().as_slice() {
                                ["system"] => "filter_present_system",
                                ["global"] => "filter_present_global",
                                ["local"] => "filter_present_local",
                                [] => return None,
                                _ => "filter_present_multiple",
                            })
                        })
                        .unwrap_or("filter_present_scope_unknown");
                    emit(phase);
                }
                return Err(GitError::Command(
                    "declared planning does not support Git filters".into(),
                ));
            }
            _ => {
                emit("filter_lookup_invalid");
                return Err(command_error(&filters.stderr));
            }
        }
        let index = self
            .output_bounded(["ls-files", "--stage", "-z"], 16 * 1024 * 1024)
            .inspect_err(|_| emit("index_capture_failed"))?;
        if !index.success {
            emit("index_query_failed");
            return Err(command_error(&index.stderr));
        }
        if index
            .stdout
            .split(|byte| *byte == 0)
            .any(|entry| entry.starts_with(b"160000 "))
        {
            emit("index_gitlink");
            return Err(GitError::Command(
                "declared planning does not support Git submodules".into(),
            ));
        }
        Ok(())
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn output_bounded<const N: usize>(
        &self,
        args: [&str; N],
        max_output_bytes: usize,
    ) -> Result<BoundedGitOutput, GitError> {
        let mut command = observation_command();
        command.args(["-C"]).arg(&self.root);
        append_observation_arguments(&mut command, args);
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        if let Some(deadline) = OBSERVATION_DEADLINE.get() {
            let remaining = deadline.saturating_duration_since(Instant::now());
            let may_spawn = observation_budget_rule::observation_may_spawn!(!remaining.is_zero());
            if !may_spawn {
                return Err(GitError::CommandTimeout { timeout_ms: 0 });
            }
            return bounded_process_output_with_timeout(command, max_output_bytes, remaining);
        }
        bounded_process_output(command, max_output_bytes)
    }

    fn output_bounded_args_until(
        &self,
        stage: &'static str,
        args: &[OsString],
        max_output_bytes: usize,
        deadline: Instant,
        total_timeout: Duration,
    ) -> Result<BoundedGitOutput, GitError> {
        let started = Instant::now();
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            Self::emit_path_introduction_timeout_diagnostic(
                stage,
                total_timeout,
                remaining,
                started.elapsed(),
                false,
                false,
            );
            return Err(GitError::CommandTimeout {
                timeout_ms: total_timeout.as_millis().min(u64::MAX as u128) as u64,
            });
        }
        let mut command = observation_command();
        command
            .args(["-C"])
            .arg(&self.root)
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        let result = bounded_process_output_with_timeout(command, max_output_bytes, remaining);
        match &result {
            Err(GitError::CommandTimeout { .. }) => {
                Self::emit_path_introduction_timeout_diagnostic(
                    stage,
                    total_timeout,
                    remaining,
                    started.elapsed(),
                    true,
                    true,
                );
            }
            Err(GitError::OutputPipeCloseTimeout { .. }) => {
                Self::emit_path_introduction_timeout_diagnostic(
                    stage,
                    total_timeout,
                    remaining,
                    started.elapsed(),
                    true,
                    false,
                );
            }
            _ => {}
        }
        result
    }

    fn emit_path_introduction_timeout_diagnostic(
        stage: &'static str,
        total_timeout: Duration,
        remaining_before: Duration,
        stage_elapsed: Duration,
        command_spawned: bool,
        direct_child_reaped: bool,
    ) {
        if !matches!(
            std::env::var("AI_COCKPIT_GIT_PATH_INTRODUCTION_DIAGNOSTICS").as_deref(),
            Ok("1")
        ) {
            return;
        }
        let line = format!(
            "ai-cockpit git-path-introduction timeout stage={stage} total_budget_ms={} remaining_before_ms={} stage_elapsed_ms={} command_spawned={command_spawned} direct_child_reaped={direct_child_reaped} descendants_reaped=not_asserted\n",
            total_timeout.as_millis(),
            remaining_before.as_millis(),
            stage_elapsed.as_millis(),
        );
        let _ = std::io::stderr().lock().write_all(line.as_bytes());
    }

    pub fn first_path_introduction_bounded(
        &self,
        head_oid: &str,
        literal_repo_path: &str,
    ) -> Result<PathIntroduction, GitError> {
        self.first_path_introduction_with_limits(
            head_oid,
            literal_repo_path,
            PATH_INTRODUCTION_OUTPUT_LIMIT,
            PATH_INTRODUCTION_HISTORY_LIMIT,
            PATH_INTRODUCTION_TIMEOUT,
        )
    }

    fn first_path_introduction_with_limits(
        &self,
        head_oid: &str,
        literal_repo_path: &str,
        output_limit: usize,
        history_limit: usize,
        timeout: Duration,
    ) -> Result<PathIntroduction, GitError> {
        if !valid_commit_oid(head_oid) {
            return Err(GitError::InvalidRevision(head_oid.to_owned()));
        }
        validate_literal_repo_path(literal_repo_path)?;
        let deadline = Instant::now() + timeout;

        let shallow = self.output_bounded_args_until(
            "shallow_status",
            &[
                "--no-replace-objects".into(),
                "rev-parse".into(),
                "--is-shallow-repository".into(),
            ],
            output_limit,
            deadline,
            timeout,
        )?;
        if !shallow.success {
            return Err(command_error(&shallow.stderr));
        }
        match std::str::from_utf8(&shallow.stdout)
            .map_err(|_| GitError::InvalidUtf8)?
            .trim()
        {
            "false" => {}
            "true" => return Err(GitError::ShallowHistory),
            _ => {
                return Err(GitError::Command(
                    "git did not return a valid shallow-repository status".into(),
                ));
            }
        }

        let current_head = self.output_bounded_args_until(
            "head_verification",
            &[
                "--no-replace-objects".into(),
                "rev-parse".into(),
                "--verify".into(),
                "HEAD^{commit}".into(),
            ],
            256,
            deadline,
            timeout,
        )?;
        if !current_head.success {
            return Err(command_error(&current_head.stderr));
        }
        let current_head = std::str::from_utf8(&current_head.stdout)
            .map_err(|_| GitError::InvalidUtf8)?
            .trim()
            .to_owned();
        if !valid_commit_oid(&current_head) {
            return Err(GitError::InvalidRevision(current_head));
        }
        if !head_oid.eq_ignore_ascii_case(&current_head) {
            return Err(GitError::HeadChanged {
                requested: head_oid.to_owned(),
                current: current_head,
            });
        }

        let pathspec = format!(":(literal){literal_repo_path}");
        let history = self.output_bounded_args_until(
            "path_history",
            &[
                "--no-replace-objects".into(),
                "log".into(),
                "--full-history".into(),
                "--topo-order".into(),
                "--reverse".into(),
                "--no-renames".into(),
                "--root".into(),
                "-m".into(),
                "--raw".into(),
                "--no-abbrev".into(),
                "--format=%H %P".into(),
                "--diff-filter=A".into(),
                current_head.clone().into(),
                "--".into(),
                pathspec.into(),
            ],
            output_limit,
            deadline,
            timeout,
        )?;
        if !history.success {
            return Err(command_error(&history.stderr));
        }
        let history_text =
            std::str::from_utf8(&history.stdout).map_err(|_| GitError::InvalidUtf8)?;
        let mut candidate_additions = BTreeMap::<String, (usize, usize)>::new();
        let mut current_commit: Option<(String, usize)> = None;
        let mut addition_entries = 0usize;
        for revision in history_text.lines() {
            if revision.is_empty() {
                continue;
            }
            if revision.starts_with(':') {
                let (metadata, _path) = revision.split_once('\t').ok_or_else(|| {
                    GitError::Command("git returned a malformed raw path addition".into())
                })?;
                let fields = metadata.split_ascii_whitespace().collect::<Vec<_>>();
                if fields.len() != 5 || fields[4] != "A" {
                    return Err(GitError::Command(
                        "git returned a malformed raw path addition".into(),
                    ));
                }
                let (commit, _) = current_commit.as_ref().ok_or_else(|| {
                    GitError::Command("git returned a path addition without a commit".into())
                })?;
                let entry = candidate_additions.get_mut(commit).ok_or_else(|| {
                    GitError::Command("git returned a path addition without a commit".into())
                })?;
                entry.1 += 1;
                addition_entries += 1;
                if addition_entries > history_limit {
                    return Err(GitError::HistoryEntryLimitExceeded {
                        count: addition_entries,
                        limit: history_limit,
                    });
                }
                continue;
            }

            let mut fields = revision.split_ascii_whitespace();
            let commit = fields.next().unwrap_or_default();
            if !valid_commit_oid(commit) {
                return Err(GitError::Command(
                    "git returned malformed path introduction history".into(),
                ));
            }
            let parents = fields.collect::<Vec<_>>();
            if parents.iter().any(|parent| !valid_commit_oid(parent)) {
                return Err(GitError::Command(
                    "git returned malformed path introduction parents".into(),
                ));
            }
            let parent_count = parents.len();
            let entry = candidate_additions
                .entry(commit.to_owned())
                .or_insert((parent_count, 0));
            if entry.0 != parent_count {
                return Err(GitError::Command(
                    "git returned inconsistent path introduction parents".into(),
                ));
            }
            current_commit = Some((commit.to_owned(), parent_count));
        }
        if candidate_additions.is_empty() {
            return Err(GitError::PathNotIntroduced(literal_repo_path.to_owned()));
        }
        let mut introductions = candidate_additions
            .into_iter()
            .filter_map(|(revision, (parent_count, additions))| {
                (additions == parent_count.max(1)).then_some(revision)
            })
            .collect::<Vec<_>>();
        if introductions.is_empty() {
            return Err(GitError::PathNotIntroduced(literal_repo_path.to_owned()));
        }
        if introductions.len() != 1 {
            return Err(GitError::AmbiguousPathIntroduction {
                count: introductions.len(),
            });
        }
        let revision = introductions.pop().expect("one path introduction");

        let ancestry = self.output_bounded_args_until(
            "introduction_ancestry",
            &[
                "--no-replace-objects".into(),
                "merge-base".into(),
                "--is-ancestor".into(),
                revision.clone().into(),
                current_head.into(),
            ],
            256,
            deadline,
            timeout,
        )?;
        match ancestry.exit_code {
            Some(0) => {}
            Some(1) => return Err(GitError::IntroductionNotAncestor),
            _ => return Err(command_error(&ancestry.stderr)),
        }

        let tree = self.output_bounded_args_until(
            "introduction_tree",
            &[
                "--no-replace-objects".into(),
                "ls-tree".into(),
                "-z".into(),
                "--full-tree".into(),
                revision.clone().into(),
                "--".into(),
                format!(":(literal){literal_repo_path}").into(),
            ],
            output_limit,
            deadline,
            timeout,
        )?;
        if !tree.success {
            return Err(command_error(&tree.stderr));
        }
        let entries = tree
            .stdout
            .split(|byte| *byte == 0)
            .filter(|entry| !entry.is_empty())
            .collect::<Vec<_>>();
        if entries.len() != 1 {
            return Err(GitError::InvalidPathIntroductionTree(
                literal_repo_path.to_owned(),
            ));
        }
        let tab = entries[0]
            .iter()
            .position(|byte| *byte == b'\t')
            .ok_or_else(|| GitError::InvalidPathIntroductionTree(literal_repo_path.to_owned()))?;
        let header = std::str::from_utf8(&entries[0][..tab]).map_err(|_| GitError::InvalidUtf8)?;
        let path = &entries[0][tab + 1..];
        let mut fields = header.split_ascii_whitespace();
        let mode = fields.next();
        let kind = fields.next();
        let blob_oid = fields.next();
        if fields.next().is_some()
            || !matches!(mode, Some("100644" | "100755"))
            || kind != Some("blob")
            || path != literal_repo_path.as_bytes()
        {
            return Err(GitError::InvalidPathIntroductionTree(
                literal_repo_path.to_owned(),
            ));
        }
        let blob_oid = blob_oid.expect("tree entry has a blob object ID");
        if !valid_commit_oid(blob_oid) {
            return Err(GitError::InvalidRevision(blob_oid.to_owned()));
        }

        let blob = self.output_bounded_args_until(
            "introduction_blob",
            &[
                "--no-replace-objects".into(),
                "cat-file".into(),
                "blob".into(),
                blob_oid.into(),
            ],
            PATH_INTRODUCTION_BLOB_LIMIT,
            deadline,
            timeout,
        )?;
        if !blob.success {
            return Err(command_error(&blob.stderr));
        }
        Ok(PathIntroduction {
            revision,
            blob_oid: blob_oid.to_owned(),
            bytes: blob.stdout,
        })
    }

    pub fn index_flags_bounded(
        &self,
        max_output_bytes: usize,
    ) -> Result<BoundedGitOutput, GitError> {
        self.output_bounded(["ls-files", "-v", "-z"], max_output_bytes)
    }

    pub fn committed_tree_bounded(
        &self,
        revision: &str,
        max_output_bytes: usize,
    ) -> Result<BoundedGitOutput, GitError> {
        if revision != "HEAD" && !valid_commit_oid(revision) {
            return Err(GitError::InvalidRevision(revision.to_owned()));
        }
        let mut command = observation_command();
        command
            .args(["-C"])
            .arg(&self.root)
            .args(["ls-tree", "-r", "-z"])
            .arg(revision)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        bounded_process_output(command, max_output_bytes)
    }

    pub fn observe_scope_paths(
        &self,
        base: &str,
        head: &str,
    ) -> Result<ScopePathObservation, GitError> {
        const BYTES: usize = 512 * 1024;
        const PATHS: usize = 4096;
        with_read_only_observation(|| {
            self.require_commit_oid_bounded(base, 256)?;
            let current = self.committed_head_bounded()?;
            if current != head {
                return Err(GitError::HeadChanged {
                    requested: head.into(),
                    current,
                });
            }
            let shallow = self.output_bounded(["rev-parse", "--is-shallow-repository"], 256)?;
            if !shallow.success || shallow.stdout.trim_ascii_end() != b"false" {
                return Err(GitError::Command(
                    "complete Git history is required to determine scope paths".into(),
                ));
            }
            if !self.is_ancestor_bounded(base, head, 4096)? {
                return Err(GitError::Command(
                    "the Contract scope base is not an ancestor of the observed candidate".into(),
                ));
            }
            let commit = self.output_bounded(
                [
                    "--no-replace-objects",
                    "diff",
                    "--name-only",
                    "-z",
                    "--no-renames",
                    "--no-ext-diff",
                    "--no-textconv",
                    "--ignore-submodules=none",
                    base,
                    head,
                    "--",
                ],
                BYTES,
            )?;
            let working = self.output_bounded(
                [
                    "--no-replace-objects",
                    "-c",
                    "core.fsmonitor=false",
                    "-c",
                    "core.untrackedCache=false",
                    "status",
                    "--porcelain=v1",
                    "-z",
                    "--no-renames",
                    "--untracked-files=all",
                    "--ignore-submodules=none",
                ],
                BYTES,
            )?;
            for result in [&commit, &working] {
                if !result.success {
                    return Err(command_error(&result.stderr));
                }
            }
            let committed_paths = parse_scope_path_records(&commit.stdout, 0, PATHS)?;
            let working_paths = parse_scope_path_records(&working.stdout, 3, PATHS)?;
            let current = self.committed_head_bounded()?;
            if current != head {
                return Err(GitError::HeadChanged {
                    requested: head.into(),
                    current,
                });
            }
            Ok(ScopePathObservation {
                base: base.into(),
                head: head.into(),
                committed_paths,
                working_paths,
            })
        })
    }

    pub fn committed_head_bounded(&self) -> Result<String, GitError> {
        let output = self.output_bounded(
            [
                "--no-replace-objects",
                "rev-parse",
                "--verify",
                "HEAD^{commit}",
            ],
            256,
        )?;
        if !output.success {
            return Err(command_error(&output.stderr));
        }
        let oid = std::str::from_utf8(&output.stdout)
            .map_err(|_| GitError::InvalidUtf8)?
            .trim_ascii_end();
        if !valid_commit_oid(oid) {
            return Err(GitError::InvalidRevision(oid.into()));
        }
        Ok(oid.to_owned())
    }

    pub fn changed_committed_paths_bounded(
        &self,
        previous: &str,
        current: &str,
        path: &str,
        max_output_bytes: usize,
    ) -> Result<BoundedGitOutput, GitError> {
        for revision in [previous, current] {
            if !valid_commit_oid(revision) {
                return Err(GitError::InvalidRevision(revision.into()));
            }
        }
        validate_literal_repo_path(path)?;
        self.output_bounded(
            [
                "--no-replace-objects",
                "--literal-pathspecs",
                "diff",
                "--no-ext-diff",
                "--no-textconv",
                "--no-renames",
                "--diff-filter=AMT",
                "--name-only",
                "-z",
                previous,
                current,
                "--",
                path,
            ],
            max_output_bytes,
        )
    }

    pub fn committed_path_bounded(
        &self,
        revision: &str,
        path: &str,
        max_output_bytes: usize,
    ) -> Result<BoundedGitOutput, GitError> {
        if !valid_commit_oid(revision) {
            return Err(GitError::InvalidRevision(revision.to_owned()));
        }
        validate_literal_repo_path(path)?;
        self.output_bounded(
            [
                "--no-replace-objects",
                "--literal-pathspecs",
                "ls-tree",
                "-z",
                revision,
                "--",
                path,
            ],
            max_output_bytes,
        )
    }

    pub fn blob_bounded(
        &self,
        object_id: &str,
        max_output_bytes: usize,
    ) -> Result<BoundedGitOutput, GitError> {
        if !valid_commit_oid(object_id) {
            return Err(GitError::InvalidRevision(object_id.to_owned()));
        }
        let mut command = observation_command();
        command
            .args(["-C"])
            .arg(&self.root)
            .args(["--no-replace-objects", "cat-file", "blob"])
            .arg(object_id)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        bounded_process_output(command, max_output_bytes)
    }

    pub fn path_patch_history_bounded(
        &self,
        head: &str,
        path: &str,
        pattern: &str,
        max_commits: usize,
    ) -> Result<BoundedGitOutput, GitError> {
        if !valid_commit_oid(head) {
            return Err(GitError::InvalidRevision(head.to_owned()));
        }
        validate_literal_repo_path(path)?;
        let selection = format!("-G{pattern}");
        let limit = format!("--max-count={}", max_commits.saturating_add(1));
        self.output_bounded(
            [
                "--no-replace-objects",
                "--literal-pathspecs",
                "log",
                "--follow",
                "--no-textconv",
                "--no-ext-diff",
                "--format=%x00%H",
                "--name-status",
                "-z",
                &limit,
                &selection,
                head,
                "--",
                path,
            ],
            1024 * 1024,
        )
    }

    pub fn unique_fetch_remote_url(&self, remote: &str) -> Option<String> {
        self.unique_remote_url(remote, false)
    }

    pub fn unique_push_remote_url(&self, remote: &str) -> Option<String> {
        self.unique_remote_url(remote, true)
    }

    fn unique_remote_url(&self, remote: &str, push: bool) -> Option<String> {
        if remote.is_empty() || remote.starts_with("-") || remote.chars().any(char::is_whitespace) {
            return None;
        }
        let output = with_read_only_observation(|| {
            if push {
                self.output_bounded(
                    ["remote", "get-url", "--push", "--all", "--", remote],
                    16 * 1024,
                )
            } else {
                self.output_bounded(["remote", "get-url", "--all", "--", remote], 16 * 1024)
            }
        })
        .ok()?;
        if !output.success {
            return None;
        }
        let mut urls = std::str::from_utf8(&output.stdout).ok()?.lines();
        let first = urls.next()?;
        (!first.is_empty() && urls.next().is_none()).then(|| first.to_owned())
    }

    pub fn exact_commit_ref_bounded(
        &self,
        reference: &str,
        max_output_bytes: usize,
    ) -> Result<String, GitError> {
        if !reference.starts_with("refs/") {
            return Err(GitError::InvalidRevision(reference.into()));
        }
        let checked = self.output_bounded(["check-ref-format", reference], max_output_bytes)?;
        if !checked.success {
            return Err(GitError::InvalidRevision(reference.into()));
        }
        let output = self.output_bounded(
            [
                "--no-replace-objects",
                "show-ref",
                "--verify",
                "--hash",
                "--",
                reference,
            ],
            max_output_bytes,
        )?;
        if !output.success {
            return Err(command_error(&output.stderr));
        }
        let oid = std::str::from_utf8(&output.stdout)
            .map_err(|_| GitError::InvalidUtf8)?
            .trim_ascii_end();
        self.require_commit_oid_bounded(oid, max_output_bytes)?;
        Ok(oid.to_owned())
    }

    pub fn require_commit_oid_bounded(
        &self,
        oid: &str,
        max_output_bytes: usize,
    ) -> Result<(), GitError> {
        if !valid_commit_oid(oid) {
            return Err(GitError::InvalidRevision(oid.into()));
        }
        let object = self.output_bounded(
            ["--no-replace-objects", "cat-file", "-t", oid],
            max_output_bytes,
        )?;
        if !object.success || object.stdout.trim_ascii_end() != b"commit" {
            return Err(GitError::InvalidRevision(oid.into()));
        }
        Ok(())
    }

    pub fn is_ancestor_bounded(
        &self,
        base: &str,
        head: &str,
        max_output_bytes: usize,
    ) -> Result<bool, GitError> {
        if !valid_commit_oid(base) {
            return Err(GitError::InvalidRevision(base.to_owned()));
        }
        if !valid_commit_oid(head) {
            return Err(GitError::InvalidRevision(head.to_owned()));
        }
        let output = self.output_bounded(
            [
                "--no-replace-objects",
                "merge-base",
                "--is-ancestor",
                base,
                head,
            ],
            max_output_bytes,
        )?;
        match output.exit_code {
            Some(0) => Ok(true),
            Some(1) => Ok(false),
            _ => Err(command_error(&output.stderr)),
        }
    }

    pub fn commit_parent_oids_bounded(
        &self,
        oid: &str,
        max_output_bytes: usize,
    ) -> Result<Vec<String>, GitError> {
        self.require_commit_oid_bounded(oid, max_output_bytes)?;
        let object = self.output_bounded(
            ["--no-replace-objects", "cat-file", "commit", oid],
            max_output_bytes,
        )?;
        if !object.success {
            return Err(command_error(&object.stderr));
        }
        object
            .stdout
            .split(|byte| *byte == b'\n')
            .take_while(|line| !line.is_empty())
            .filter_map(|line| line.strip_prefix(b"parent "))
            .map(|parent| {
                let parent = std::str::from_utf8(parent).map_err(|_| GitError::InvalidUtf8)?;
                if !valid_commit_oid(parent) {
                    return Err(GitError::InvalidRevision(parent.into()));
                }
                Ok(parent.to_owned())
            })
            .collect()
    }

    pub fn commit_tree_oid_until(
        worktree: &Path,
        commit: &str,
        deadline: Instant,
    ) -> Result<String, GitError> {
        if !valid_commit_oid(commit) {
            return Err(GitError::InvalidRevision(commit.to_owned()));
        }
        let run = |arguments: &[&str]| {
            let mut command = with_read_only_observation(observation_command);
            command
                .current_dir(worktree)
                .arg("--no-replace-objects")
                .args(arguments);
            #[cfg(unix)]
            {
                use std::os::unix::process::CommandExt;
                command.process_group(0);
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(GitError::CommandTimeout { timeout_ms: 0 });
            }
            let output = bounded_process_output_with_timeout(command, 256, remaining)?;
            if !output.success {
                return Err(command_error(&output.stderr));
            }
            Ok(output)
        };
        if run(&["cat-file", "-t", commit])?.stdout.trim_ascii_end() != b"commit" {
            return Err(GitError::InvalidRevision(commit.to_owned()));
        }
        let selector = format!("{commit}^{{tree}}");
        let output = run(&["rev-parse", "--verify", "--end-of-options", &selector])?;
        let tree = std::str::from_utf8(output.stdout.trim_ascii_end())
            .map_err(|_| GitError::InvalidUtf8)?;
        if !valid_commit_oid(tree) || tree.len() != commit.len() {
            return Err(GitError::InvalidRevision(tree.to_owned()));
        }
        Ok(tree.to_owned())
    }

    pub fn resolve_commit_bounded(
        &self,
        revision: &str,
        max_output_bytes: usize,
    ) -> Result<String, GitError> {
        let selector = format!("{revision}^{{commit}}");
        let output = self.output_bounded(
            [
                "--no-replace-objects",
                "rev-parse",
                "--verify",
                "--end-of-options",
                &selector,
            ],
            max_output_bytes,
        )?;
        if !output.success {
            return Err(command_error(&output.stderr));
        }
        let oid = std::str::from_utf8(&output.stdout)
            .map_err(|_| GitError::InvalidUtf8)?
            .trim_ascii_end();
        self.require_commit_oid_bounded(oid, max_output_bytes)?;
        Ok(oid.to_owned())
    }

    fn merge_base_output_bounded(
        &self,
        base: &str,
        head: &str,
        max_output_bytes: usize,
    ) -> Result<BoundedGitOutput, GitError> {
        for oid in [base, head] {
            if !valid_commit_oid(oid) {
                return Err(GitError::InvalidRevision(oid.into()));
            }
        }
        let shallow = self.output_bounded(["rev-parse", "--is-shallow-repository"], 256)?;
        if !shallow.success {
            return Err(command_error(&shallow.stderr));
        }
        if shallow.stdout.trim_ascii_end() != b"false" {
            return Err(GitError::ShallowHistory);
        }
        self.output_bounded(
            ["--no-replace-objects", "merge-base", "--all", base, head],
            max_output_bytes,
        )
    }

    pub fn unique_merge_base_bounded(
        &self,
        base: &str,
        head: &str,
        max_output_bytes: usize,
    ) -> Result<Option<String>, GitError> {
        let output = self.merge_base_output_bounded(base, head, max_output_bytes)?;
        match output.exit_code {
            Some(0) => {
                let stdout =
                    std::str::from_utf8(&output.stdout).map_err(|_| GitError::InvalidUtf8)?;
                let mut lines = stdout.lines();
                let Some(oid) = lines.next() else {
                    return Ok(None);
                };
                if lines.next().is_some() {
                    return Ok(None);
                }
                self.require_commit_oid_bounded(oid, max_output_bytes)?;
                Ok(Some(oid.to_owned()))
            }
            Some(1) => Ok(None),
            _ => Err(command_error(&output.stderr)),
        }
    }

    pub fn has_exact_merge_base_bounded(
        &self,
        base: &str,
        head: &str,
        expected: &str,
        max_output_bytes: usize,
    ) -> Result<bool, GitError> {
        if !valid_commit_oid(expected) {
            return Err(GitError::InvalidRevision(expected.into()));
        }
        let output = self.merge_base_output_bounded(base, head, max_output_bytes)?;
        match output.exit_code {
            Some(0) => Ok(output.stdout.trim_ascii_end() == expected.as_bytes()),
            Some(1) => Ok(false),
            _ => Err(command_error(&output.stderr)),
        }
    }

    pub fn recovery_index_bounded(
        &self,
        max_output_bytes: usize,
    ) -> Result<BoundedGitOutput, GitError> {
        with_read_only_observation(|| {
            self.output_bounded(["ls-files", "-s", "-z"], max_output_bytes)
        })
    }

    pub fn source_snapshot_bounded(
        &self,
        max_output_bytes: usize,
    ) -> Result<BoundedSourceSnapshot, GitError> {
        let status = self.output_bounded(
            [
                "-c",
                "core.fsmonitor=false",
                "status",
                "--porcelain=v2",
                "--branch",
                "--untracked-files=all",
                "-z",
            ],
            max_output_bytes,
        )?;
        if !status.success {
            return Err(command_error(&status.stderr));
        }
        let tree = self.output_bounded(["ls-files", "-s", "-z"], max_output_bytes)?;
        if !tree.success {
            return Err(command_error(&tree.stderr));
        }
        let mut source_tree_hasher = Sha256::new();
        for record in tree
            .stdout
            .split(|byte| *byte == 0)
            .filter(|record| !record.is_empty())
        {
            let Some(tab) = record.iter().position(|byte| *byte == b'\t') else {
                continue;
            };
            let path = &record[tab + 1..];
            if is_ai_path(path) {
                continue;
            }
            source_tree_hasher.update(record);
            source_tree_hasher.update([0]);
        }
        let (changed_paths, _) = status_change_facts_nul(&status.stdout)?;
        Ok(BoundedSourceSnapshot {
            head: status_v2_head_nul(&status.stdout)?,
            changed_paths,
            tree_digest: digest(&tree.stdout),
            source_tree_digest: format!("sha256:{}", hex::encode(source_tree_hasher.finalize())),
        })
    }

    pub fn registered_worktree_paths_bounded(
        &self,
        max_output_bytes: usize,
    ) -> Result<Vec<PathBuf>, GitError> {
        with_read_only_observation(|| {
            let result =
                self.output_bounded(["worktree", "list", "--porcelain", "-z"], max_output_bytes)?;
            if !result.success {
                return Err(command_error(&result.stderr));
            }
            let mut paths = Vec::new();
            let mut at_start = true;
            for field in result.stdout.split(|byte| *byte == 0) {
                if field.is_empty() {
                    at_start = true;
                    continue;
                }
                if !at_start {
                    continue;
                }
                let path = field
                    .strip_prefix(b"worktree ")
                    .ok_or_else(|| GitError::InvalidTopology(self.root.clone()))?;
                let path =
                    PathBuf::from(std::str::from_utf8(path).map_err(|_| GitError::InvalidUtf8)?);
                if !path.is_absolute() {
                    return Err(GitError::InvalidTopology(path));
                }
                paths.push(path);
                at_start = false;
            }
            if paths.is_empty() || !result.stdout.ends_with(b"\0\0") {
                return Err(GitError::InvalidTopology(self.root.clone()));
            }
            Ok(paths)
        })
    }

    pub fn topology(&self) -> Result<GitTopology, GitError> {
        self.topology_with_path_pair(false)
    }

    pub fn topology_with_bounded_path_pair(&self) -> Result<GitTopology, GitError> {
        self.topology_with_path_pair(!cfg!(windows))
    }

    pub fn observe_registered_root_topology(root: &Path) -> Result<Option<GitTopology>, GitError> {
        let Some(deadline) = inherited_observation_deadline() else {
            return Ok(None);
        };
        if cfg!(windows) || !root.is_absolute() {
            return Ok(None);
        }
        if Instant::now() >= deadline {
            return Err(GitError::CommandTimeout { timeout_ms: 0 });
        }
        if root.to_str().is_none()
            || !topology_path_pair::rooted_query_may_use_native_environment(|name| {
                std::env::var_os(name).is_some()
            })
            || !std::fs::canonicalize(root).is_ok_and(|canonical| canonical == root)
        {
            return Ok(None);
        }
        let capture = topology_path_pair::observe_pair_before(deadline, || {
            let mut command = observation_command();
            command.arg("-C").arg(root);
            append_observation_arguments(
                &mut command,
                [
                    "rev-parse",
                    "--show-toplevel",
                    "--git-dir",
                    "--git-common-dir",
                ],
            );
            #[cfg(test)]
            topology_path_pair::note_test_query("rooted_pair");
            observation_output(command)
        });
        let Some((git_dir, common_dir)) =
            topology_path_pair::select_rooted_pair(capture, root, || Instant::now() < deadline)?
        else {
            return Ok(None);
        };
        Self {
            root: root.to_owned(),
        }
        .topology_with_observed_paths(root.to_owned(), git_dir, common_dir)
        .map(Some)
    }

    fn topology_with_path_pair(&self, bounded_pair: bool) -> Result<GitTopology, GitError> {
        let repository_root = std::fs::canonicalize(&self.root)
            .map_err(|_| GitError::InvalidTopology(self.root.clone()))?;
        let legacy = || {
            #[cfg(test)]
            topology_path_pair::note_test_query("git_dir");
            let git_dir = resolve_git_path(
                &repository_root,
                self.run(["rev-parse", "--git-dir"])?.trim(),
            )?;
            #[cfg(test)]
            topology_path_pair::note_test_query("common_dir");
            let common_dir = resolve_git_path(
                &repository_root,
                self.run(["rev-parse", "--git-common-dir"])?.trim(),
            )?;
            Ok((git_dir, common_dir))
        };
        let (git_dir, common_dir) = if bounded_pair
            && self.root == repository_root
            && let Some(deadline) = inherited_observation_deadline()
        {
            let capture = topology_path_pair::observe_pair_before(deadline, || {
                let mut command = observation_command();
                command.arg("-C").arg(&self.root);
                append_observation_arguments(
                    &mut command,
                    ["rev-parse", "--git-dir", "--git-common-dir"],
                );
                #[cfg(test)]
                topology_path_pair::note_test_query("pair");
                observation_output(command)
            });
            topology_path_pair::select_pair(
                capture,
                &repository_root,
                || Instant::now() < deadline,
                legacy,
            )?
        } else {
            legacy()?
        };
        self.topology_with_observed_paths(repository_root, git_dir, common_dir)
    }

    fn topology_with_observed_paths(
        &self,
        repository_root: PathBuf,
        git_dir: PathBuf,
        common_dir: PathBuf,
    ) -> Result<GitTopology, GitError> {
        #[cfg(test)]
        topology_path_pair::note_test_query("branch");
        let branch = self.run(["branch", "--show-current"])?.trim().to_owned();
        #[cfg(test)]
        topology_path_pair::note_test_query("head");
        let head_output = self.run(["rev-parse", "--verify", "HEAD"]);
        let head = head_output.ok().map(|value| value.trim().to_owned());
        let kind = if git_dir == common_dir {
            GitTopologyKind::PrimaryWorktree
        } else {
            GitTopologyKind::LinkedWorktree
        };
        Ok(GitTopology {
            repository_root: repository_root.clone(),
            git_dir,
            common_dir,
            worktree_path: repository_root,
            branch: (!branch.is_empty()).then_some(branch),
            head,
            kind,
        })
    }

    pub fn snapshot(&self) -> Result<RepositorySnapshot, GitError> {
        let status = self.run([
            "status",
            "--porcelain=v2",
            "--branch",
            "--untracked-files=all",
        ])?;
        let head = status_v2_head(&status);
        let mut git_calls = 2;
        let diff = if !status_v2_has_changes(&status) {
            String::new()
        } else if head.is_some() {
            git_calls += 1;
            self.run([
                "-c",
                "core.quotePath=false",
                "diff",
                "HEAD",
                "--no-ext-diff",
                "--no-color",
                "--unified=0",
            ])?
        } else {
            git_calls += 1;
            self.run([
                "-c",
                "core.quotePath=false",
                "diff",
                "--cached",
                "--no-ext-diff",
                "--no-color",
                "--unified=0",
            ])?
        };
        let tree = self.run(["ls-files", "-s"])?;
        let (changed_paths, change_kinds) = status_change_facts(&status);
        let mut change_evidence = changed_paths
            .iter()
            .map(|path| {
                (
                    path.clone(),
                    ChangeEvidence {
                        path: path.clone(),
                        kind: change_kinds
                            .get(path)
                            .cloned()
                            .unwrap_or(ChangeKind::Unknown),
                        added_lines: Vec::new(),
                        added_line_origins: Vec::new(),
                        removed_lines: Vec::new(),
                        after_text: None,
                        content_state: ChangeContentState::Unavailable,
                    },
                )
            })
            .collect::<BTreeMap<_, _>>();
        apply_patch_facts(&diff, &mut change_evidence, None);
        let mut changed_hasher = Sha256::new();
        let mut changed_files_read = 0;
        let mut changed_files_hashed = 0;
        let mut changed_bytes_read = 0_u64;
        let mut changed_bytes_hashed = 0_u64;
        let mut hashed_paths = BTreeSet::new();
        for change in change_evidence
            .values()
            .filter(|change| !change.path.starts_with(".ai/"))
        {
            changed_hasher.update(change.path.as_bytes());
            changed_hasher.update([0]);
            changed_hasher.update(change_kind_name(&change.kind).as_bytes());
            changed_hasher.update([0]);
            for line in &change.removed_lines {
                changed_hasher.update(b"-");
                changed_hasher.update(line.as_bytes());
                changed_hasher.update([0]);
            }
            for line in &change.added_lines {
                changed_hasher.update(b"+");
                changed_hasher.update(line.as_bytes());
                changed_hasher.update([0]);
            }
        }
        let mut changed_file_block = None;
        for relative in &changed_paths {
            if relative.starts_with(".ai/") {
                continue;
            }
            if !hashed_paths.insert(relative.clone()) {
                continue;
            }
            let capture_text = change_evidence
                .get(relative)
                .is_some_and(|change| change.content_state != ChangeContentState::TooLarge);
            let read = std::fs::File::open(self.root.join(relative)).and_then(|file| {
                read_changed_file(
                    file,
                    changed_file_block.get_or_insert_with(new_changed_file_block),
                    capture_text,
                    Some((&mut changed_hasher, relative)),
                )
            });
            if let Ok(observed) = read {
                changed_files_read += 1;
                changed_files_hashed += 1;
                changed_bytes_read = changed_bytes_read.saturating_add(observed.byte_count);
                changed_bytes_hashed = changed_bytes_hashed.saturating_add(observed.byte_count);
                if let Some(change) = change_evidence.get_mut(relative) {
                    apply_changed_file_content(change, observed);
                }
            } else if let Some(change) = change_evidence.get_mut(relative)
                && change.kind == ChangeKind::Deleted
            {
                change.content_state = ChangeContentState::Deleted;
            }
        }
        let dependency_paths = [
            "Cargo.toml",
            "Cargo.lock",
            "package.json",
            "package-lock.json",
            "pnpm-lock.yaml",
            "yarn.lock",
            "pyproject.toml",
            "poetry.lock",
            "go.mod",
            "go.sum",
        ];
        let mut dependency_hasher = Sha256::new();
        let mut files_read = 0;
        let mut files_hashed = 0;
        let mut bytes_read = 0_u64;
        let mut bytes_hashed = 0_u64;
        for relative in dependency_paths {
            if !hashed_paths.insert(relative.into()) {
                continue;
            }
            let path = self.root.join(relative);
            if let Ok(bytes) = std::fs::read(&path) {
                dependency_hasher.update(relative.as_bytes());
                dependency_hasher.update([0]);
                dependency_hasher.update(&bytes);
                files_read += 1;
                files_hashed += 1;
                bytes_read = bytes_read.saturating_add(bytes.len() as u64);
                bytes_hashed = bytes_hashed.saturating_add(bytes.len() as u64);
            }
        }
        let mut source_tree_hasher = Sha256::new();
        for line in tree.lines() {
            let Some((_, path)) = line.split_once('\t') else {
                continue;
            };
            if path == ".ai" || path.starts_with(".ai/") {
                continue;
            }
            source_tree_hasher.update(path.as_bytes());
            source_tree_hasher.update([0]);
            source_tree_hasher.update(line.as_bytes());
            source_tree_hasher.update([0]);
        }
        Ok(RepositorySnapshot {
            root: self.root.clone(),
            git_root: self.root.clone(),
            head: head.filter(|value| !value.is_empty()),
            changed_paths,
            change_evidence: change_evidence.into_values().collect(),
            git_calls,
            tree_digest: digest(tree.as_bytes()),
            diff_digest: format!("sha256:{}", hex::encode(changed_hasher.finalize())),
            dependency_fingerprint: format!("sha256:{}", hex::encode(dependency_hasher.finalize())),
            files_read: files_read + changed_files_read,
            files_hashed: files_hashed + changed_files_hashed,
            bytes_read: bytes_read.saturating_add(changed_bytes_read),
            bytes_hashed: bytes_hashed.saturating_add(changed_bytes_hashed),
            source_tree_digest: Some(digest(&source_tree_hasher.finalize())),
        })
    }

    pub fn snapshot_against(&self, base: &str) -> Result<RepositorySnapshot, GitError> {
        let mut snapshot = self.snapshot()?;
        let working_change_evidence = std::mem::take(&mut snapshot.change_evidence);
        let Some(head) = snapshot.head.clone() else {
            return Err(GitError::Command(
                "comparison snapshot requires a committed HEAD".into(),
            ));
        };
        let name_status = self.run([
            "-c",
            "core.quotePath=false",
            "diff",
            "--name-status",
            "--no-renames",
            "-z",
            "--no-ext-diff",
            "--no-color",
            base,
            head.as_str(),
        ])?;
        let patch = self.run([
            "-c",
            "core.quotePath=false",
            "diff",
            "--no-ext-diff",
            "--no-color",
            "--unified=0",
            base,
            head.as_str(),
        ])?;
        let (mut changed_paths, change_kinds) = comparison_change_facts(&name_status);
        let mut change_evidence = changed_paths
            .iter()
            .map(|path| {
                (
                    path.clone(),
                    ChangeEvidence {
                        path: path.clone(),
                        kind: change_kinds
                            .get(path)
                            .cloned()
                            .unwrap_or(ChangeKind::Unknown),
                        added_lines: Vec::new(),
                        added_line_origins: Vec::new(),
                        removed_lines: Vec::new(),
                        after_text: None,
                        content_state: ChangeContentState::Unavailable,
                    },
                )
            })
            .collect::<BTreeMap<_, _>>();
        apply_patch_facts(&patch, &mut change_evidence, None);
        for change in working_change_evidence {
            if !changed_paths.iter().any(|path| path == &change.path) {
                changed_paths.push(change.path.clone());
                change_evidence.insert(change.path.clone(), change);
            }
        }
        changed_paths.sort();
        changed_paths.dedup();
        let mut changed_file_block = None;
        for change in change_evidence.values_mut() {
            let capture_text = change.content_state != ChangeContentState::TooLarge;
            match std::fs::File::open(self.root.join(&change.path)).and_then(|file| {
                read_changed_file(
                    file,
                    changed_file_block.get_or_insert_with(new_changed_file_block),
                    capture_text,
                    None,
                )
            }) {
                Ok(observed) => apply_changed_file_content(change, observed),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    change.content_state = ChangeContentState::Deleted;
                }
                Err(_) => {
                    change.content_state = ChangeContentState::Unavailable;
                }
            }
        }
        snapshot.changed_paths = changed_paths;
        snapshot.change_evidence = change_evidence.into_values().collect();
        snapshot.git_calls = snapshot.git_calls.saturating_add(2);
        snapshot.diff_digest = digest(patch.as_bytes());
        Ok(snapshot)
    }

    pub fn source_snapshot_against_bounded(
        &self,
        base: &str,
        max_output_bytes: usize,
    ) -> Result<RepositorySnapshot, GitError> {
        if !valid_commit_oid(base) {
            return Err(GitError::InvalidRevision(base.to_owned()));
        }
        if base.len() != 40 {
            return Err(GitError::Command(
                "legacy source patch v1 supports only SHA-1 object IDs".into(),
            ));
        }
        let working = self.source_snapshot_bounded(max_output_bytes)?;
        let head = working.head.clone().ok_or_else(|| {
            GitError::Command("comparison snapshot requires a committed HEAD".into())
        })?;
        if head.len() != 40 {
            return Err(GitError::Command(
                "legacy source patch v1 supports only SHA-1 object IDs".into(),
            ));
        }
        let name_status = self.output_bounded(
            [
                "-c",
                "core.quotePath=false",
                "diff",
                "--name-status",
                "--no-renames",
                "-z",
                "-O/dev/null",
                "--no-ext-diff",
                "--no-color",
                base,
                head.as_str(),
                "--",
                ".",
                ":(exclude).ai",
                ":(exclude).ai/**",
            ],
            max_output_bytes,
        )?;
        if !name_status.success {
            return Err(command_error(&name_status.stderr));
        }
        let name_status_text =
            String::from_utf8(name_status.stdout).map_err(|_| GitError::InvalidUtf8)?;
        let (mut changed_paths, change_kinds) = comparison_change_facts(&name_status_text);
        changed_paths.retain(|path| path != ".ai" && !path.starts_with(".ai/"));
        let mut change_evidence = changed_paths
            .iter()
            .map(|path| {
                (
                    path.clone(),
                    ChangeEvidence {
                        path: path.clone(),
                        kind: change_kinds
                            .get(path)
                            .cloned()
                            .unwrap_or(ChangeKind::Unknown),
                        added_lines: Vec::new(),
                        added_line_origins: Vec::new(),
                        removed_lines: Vec::new(),
                        after_text: None,
                        content_state: ChangeContentState::Unavailable,
                    },
                )
            })
            .collect::<BTreeMap<_, _>>();
        let patch = self.output_bounded(
            [
                "-c",
                "core.quotePath=false",
                "diff",
                "--no-ext-diff",
                "--no-textconv",
                "--no-color",
                "--no-renames",
                "--diff-algorithm=myers",
                "--binary",
                "--full-index",
                "--submodule=short",
                "--ignore-submodules=none",
                "--src-prefix=a/",
                "--dst-prefix=b/",
                "--unified=0",
                "-O/dev/null",
                base,
                head.as_str(),
                "--",
                ".",
                ":(exclude).ai",
                ":(exclude).ai/**",
            ],
            max_output_bytes,
        )?;
        if !patch.success {
            return Err(command_error(&patch.stderr));
        }
        let canonical_patch = canonical_source_patch_v1(&patch.stdout)?;
        let patch_text = String::from_utf8_lossy(&canonical_patch);
        apply_patch_facts(&patch_text, &mut change_evidence, Some(&changed_paths));
        for change in change_evidence.values_mut() {
            if change.kind == ChangeKind::Deleted {
                change.content_state = ChangeContentState::Deleted;
            }
        }
        let empty_digest = digest(b"");
        Ok(RepositorySnapshot {
            root: self.root.clone(),
            git_root: self.root.clone(),
            head: Some(head),
            changed_paths,
            change_evidence: change_evidence.into_values().collect(),
            git_calls: 4,
            tree_digest: working.tree_digest,
            diff_digest: digest(&canonical_patch),
            dependency_fingerprint: empty_digest,
            files_read: 0,
            files_hashed: 0,
            bytes_read: 0,
            bytes_hashed: 0,
            source_tree_digest: Some(working.source_tree_digest),
        })
    }

    fn run<const N: usize>(&self, args: [&str; N]) -> Result<String, GitError> {
        let mut command = observation_command();
        command.args(["-C"]).arg(&self.root);
        append_observation_arguments(&mut command, args);
        let output = observation_output(command)?;
        if !output.success {
            return Err(command_error(&output.stderr));
        }
        String::from_utf8(output.stdout).map_err(|_| GitError::InvalidUtf8)
    }
}

fn command_error(stderr: &[u8]) -> GitError {
    GitError::Command(String::from_utf8_lossy(stderr).trim().to_owned())
}

fn resolve_git_path(root: &Path, value: &str) -> Result<PathBuf, GitError> {
    let path = if Path::new(value).is_absolute() {
        PathBuf::from(value)
    } else {
        root.join(value)
    };
    std::fs::canonicalize(&path).map_err(|_| GitError::InvalidTopology(path))
}

fn status_change_facts(status: &str) -> (Vec<String>, BTreeMap<String, ChangeKind>) {
    let mut kinds = BTreeMap::new();
    for line in status.lines() {
        let (code, raw_path) = if let Some(path) = line.strip_prefix("? ") {
            ("??", path)
        } else if let Some(path) = line.strip_prefix("1 ") {
            let mut fields = path.splitn(8, ' ');
            let Some(code) = fields.next() else {
                continue;
            };
            let Some(path) = fields.nth(6) else {
                continue;
            };
            (code, path)
        } else if let Some(path) = line.strip_prefix("2 ") {
            let mut fields = path.splitn(9, ' ');
            let Some(code) = fields.next() else {
                continue;
            };
            let Some(path) = fields.nth(7) else {
                continue;
            };
            (
                code,
                path.split_once('\t').map_or(path, |(target, _)| target),
            )
        } else if let Some(path) = line.strip_prefix("u ") {
            let mut fields = path.splitn(10, ' ');
            let Some(code) = fields.next() else {
                continue;
            };
            let Some(path) = fields.nth(8) else {
                continue;
            };
            (code, path)
        } else {
            continue;
        };
        let Some(path) = normalize_changed_paths([raw_path]).into_iter().next() else {
            continue;
        };
        let kind = change_kind_from_status_code(code);
        kinds.insert(path, kind);
    }
    (kinds.keys().cloned().collect(), kinds)
}

fn parse_scope_path_records(
    bytes: &[u8],
    prefix: usize,
    limit: usize,
) -> Result<Vec<String>, GitError> {
    if bytes.is_empty() {
        return Ok(Vec::new());
    }
    let Some(records) = bytes.strip_suffix(&[0]) else {
        return Err(GitError::Command(
            "incomplete Git scope path records".into(),
        ));
    };
    let mut paths = BTreeSet::new();
    for (index, record) in records.split(|byte| *byte == 0).enumerate() {
        if index >= limit {
            return Err(GitError::Command("too many Git scope path records".into()));
        }
        if prefix == 3 {
            let Some([left, right, b' ']) = record.get(..3) else {
                return Err(GitError::Command("invalid Git scope status record".into()));
            };
            if [left, right]
                .into_iter()
                .any(|value| !b" MADTUC?!".contains(value) || *value == b'C')
            {
                return Err(GitError::Command(
                    "unsupported Git scope status record".into(),
                ));
            }
        }
        let path = std::str::from_utf8(record.get(prefix..).unwrap_or_default())
            .map_err(|_| GitError::InvalidUtf8)?;
        validate_literal_repo_path(path)?;
        if path.trim() != path {
            return Err(GitError::InvalidLiteralPath(path.into()));
        }
        if path != ".ai" && !path.starts_with(".ai/") {
            paths.insert(path.to_owned());
        }
    }
    Ok(paths.into_iter().collect())
}

fn status_change_facts_nul(
    status: &[u8],
) -> Result<(Vec<String>, BTreeMap<String, ChangeKind>), GitError> {
    let mut kinds = BTreeMap::new();
    let mut records = status
        .split(|byte| *byte == 0)
        .filter(|record| !record.is_empty());
    while let Some(record) = records.next() {
        let record = std::str::from_utf8(record).map_err(|_| GitError::InvalidUtf8)?;
        let mut renamed_source = None;
        let parsed = if let Some(path) = record.strip_prefix("? ") {
            Some(("??", path))
        } else if let Some(fields) = record.strip_prefix("1 ") {
            let columns = fields.splitn(8, ' ').collect::<Vec<_>>();
            (columns.len() == 8).then(|| (columns[0], columns[7]))
        } else if let Some(fields) = record.strip_prefix("2 ") {
            let columns = fields.splitn(9, ' ').collect::<Vec<_>>();
            let original_path = records.next();
            if columns.len() != 9 {
                None
            } else {
                if columns[0].contains('R')
                    && let Some(original_path) = original_path
                {
                    renamed_source = Some(
                        std::str::from_utf8(original_path).map_err(|_| GitError::InvalidUtf8)?,
                    );
                }
                Some((columns[0], columns[8]))
            }
        } else if let Some(fields) = record.strip_prefix("u ") {
            let columns = fields.splitn(10, ' ').collect::<Vec<_>>();
            (columns.len() == 10).then(|| (columns[0], columns[9]))
        } else {
            None
        };
        let Some((code, raw_path)) = parsed else {
            continue;
        };
        let Some(path) = normalize_changed_paths([raw_path]).into_iter().next() else {
            continue;
        };
        kinds.insert(path, change_kind_from_status_code(code));
        if let Some(original_path) = renamed_source
            && let Some(path) = normalize_changed_paths([original_path]).into_iter().next()
        {
            kinds.insert(path, ChangeKind::Deleted);
        }
    }
    Ok((kinds.keys().cloned().collect(), kinds))
}

fn status_v2_head(status: &str) -> Option<String> {
    let head = status
        .lines()
        .find_map(|line| line.strip_prefix("# branch.oid "))?;
    valid_commit_oid(head).then(|| head.to_owned())
}

fn status_v2_head_nul(status: &[u8]) -> Result<Option<String>, GitError> {
    for record in status.split(|byte| *byte == 0) {
        let Some(head) = record.strip_prefix(b"# branch.oid ") else {
            continue;
        };
        let head = std::str::from_utf8(head).map_err(|_| GitError::InvalidUtf8)?;
        return Ok(valid_commit_oid(head).then(|| head.to_owned()));
    }
    Ok(None)
}

fn canonical_source_patch_v1(patch: &[u8]) -> Result<Vec<u8>, GitError> {
    let mut canonical = Vec::with_capacity(patch.len());
    let mut start = 0;
    while start < patch.len() {
        if !patch[start..].starts_with(b"diff --git ") {
            return Err(unsupported_source_patch_v1(
                "expected a regular diff header",
            ));
        }
        let next = source_patch_v1_block_end(patch, start);
        let block = &patch[start..next];
        let binary = block
            .split_inclusive(|byte| *byte == b'\n')
            .take_while(|line| !line.starts_with(b"@@ "))
            .any(|line| line.strip_suffix(b"\n").unwrap_or(line) == b"GIT binary patch");
        let mut metadata = true;
        for line in block.split_inclusive(|byte| *byte == b'\n') {
            let bare = line.strip_suffix(b"\n").unwrap_or(line);
            if metadata {
                for prefix in [
                    b"new file mode ".as_slice(),
                    b"deleted file mode ",
                    b"old mode ",
                    b"new mode ",
                ] {
                    if let Some(mode) = bare.strip_prefix(prefix) {
                        validate_source_patch_v1_mode(mode)?;
                    }
                }
            }
            if metadata && bare.starts_with(b"index ") {
                let mut fields = bare[b"index ".len()..].split(|byte| *byte == b' ');
                let ids = fields.next().unwrap_or_default();
                let mode = fields.next();
                if fields.next().is_some()
                    || ids.len() != 82
                    || &ids[40..42] != b".."
                    || !ids[..40].iter().all(u8::is_ascii_hexdigit)
                    || !ids[42..].iter().all(u8::is_ascii_hexdigit)
                {
                    return Err(unsupported_source_patch_v1("expected full SHA-1 index IDs"));
                }
                if let Some(mode) = mode {
                    validate_source_patch_v1_mode(mode)?;
                }
                if binary {
                    canonical.extend_from_slice(line);
                } else {
                    canonical.extend_from_slice(b"index ");
                    canonical.extend_from_slice(&ids[..8]);
                    canonical.extend_from_slice(b"..");
                    canonical.extend_from_slice(&ids[42..50]);
                    if let Some(mode) = mode {
                        canonical.push(b' ');
                        canonical.extend_from_slice(mode);
                    }
                    if line.ends_with(b"\n") {
                        canonical.push(b'\n');
                    }
                }
            } else {
                canonical.extend_from_slice(line);
            }
            if bare.starts_with(b"@@ ") || bare == b"GIT binary patch" {
                metadata = false;
            }
        }
        start = next;
    }
    Ok(canonical)
}

fn source_patch_v1_block_end(patch: &[u8], start: usize) -> usize {
    patch[start..]
        .windows(b"\ndiff --git ".len())
        .position(|window| window == b"\ndiff --git ")
        .map_or(patch.len(), |offset| start + offset + 1)
}

fn validate_source_patch_v1_mode(mode: &[u8]) -> Result<(), GitError> {
    if matches!(mode, b"100644" | b"100755" | b"120000") {
        Ok(())
    } else {
        Err(unsupported_source_patch_v1(
            "unsupported non-blob file mode",
        ))
    }
}

fn unsupported_source_patch_v1(reason: &str) -> GitError {
    GitError::Command(format!("unsupported legacy source patch v1: {reason}"))
}

fn valid_commit_oid(head: &str) -> bool {
    matches!(head.len(), 40 | 64) && head.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn validate_literal_repo_path(path: &str) -> Result<(), GitError> {
    let drive_prefixed = path.as_bytes().get(1) == Some(&b':')
        && path.as_bytes().first().is_some_and(u8::is_ascii_alphabetic);
    if path.is_empty()
        || path.as_bytes().contains(&0)
        || path.starts_with('/')
        || path.contains('\\')
        || drive_prefixed
        || path
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..")
    {
        return Err(GitError::InvalidLiteralPath(path.to_owned()));
    }
    Ok(())
}

fn status_v2_has_changes(status: &str) -> bool {
    status
        .lines()
        .any(|line| !line.is_empty() && !line.starts_with("# "))
}

fn change_kind_from_status_code(code: &str) -> ChangeKind {
    if code.contains('D') {
        ChangeKind::Deleted
    } else if code.contains('R') {
        ChangeKind::Renamed
    } else if code.contains('C') {
        ChangeKind::Copied
    } else if code.contains('A') || code == "??" {
        ChangeKind::Added
    } else if code.trim().is_empty() {
        ChangeKind::Unknown
    } else {
        ChangeKind::Modified
    }
}

fn comparison_change_facts(status: &str) -> (Vec<String>, BTreeMap<String, ChangeKind>) {
    let mut kinds = BTreeMap::new();
    let mut fields = status.split('\0');
    while let Some(code) = fields.next() {
        if code.is_empty() {
            continue;
        }
        let Some(raw_path) = fields.next() else {
            break;
        };
        let Some(path) = normalize_changed_paths([raw_path]).into_iter().next() else {
            continue;
        };
        let kind = match code.as_bytes().first().copied() {
            Some(b'A') => ChangeKind::Added,
            Some(b'D') => ChangeKind::Deleted,
            Some(b'M') => ChangeKind::Modified,
            Some(b'R') => ChangeKind::Renamed,
            Some(b'C') => ChangeKind::Copied,
            _ => ChangeKind::Unknown,
        };
        kinds.insert(path, kind);
    }
    (kinds.keys().cloned().collect(), kinds)
}

const CHANGE_FILE_BLOCK_BYTES: usize = 32 * 1024;

fn new_changed_file_block() -> [u8; CHANGE_FILE_BLOCK_BYTES] {
    [0; CHANGE_FILE_BLOCK_BYTES]
}

struct ChangedFileRead {
    byte_count: u64,
    captured: Option<Vec<u8>>,
}

fn read_changed_file(
    mut reader: impl Read,
    buffer: &mut [u8; CHANGE_FILE_BLOCK_BYTES],
    capture_text: bool,
    hash: Option<(&mut Sha256, &str)>,
) -> std::io::Result<ChangedFileRead> {
    let mut pending_hash = hash.as_ref().map(|(prior, relative)| {
        let mut next = (**prior).clone();
        next.update(relative.as_bytes());
        next.update([0]);
        next
    });
    let mut observed = ChangedFileRead {
        byte_count: 0,
        captured: capture_text.then(Vec::new),
    };
    loop {
        let used = match reader.read(buffer) {
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            result => result?,
        };
        if used == 0 {
            break;
        }
        let bytes = &buffer[..used];
        observed.byte_count = observed.byte_count.saturating_add(used as u64);
        if let Some(hasher) = &mut pending_hash {
            hasher.update(bytes);
        }
        if observed.byte_count > MAX_CHANGE_TEXT_BYTES as u64 {
            observed.captured = None;
        } else if let Some(retained) = &mut observed.captured {
            let needed = retained.len() + used;
            if needed > retained.capacity() {
                let next = retained
                    .capacity()
                    .saturating_mul(2)
                    .max(needed)
                    .min(MAX_CHANGE_TEXT_BYTES);
                retained
                    .try_reserve_exact(next - retained.len())
                    .map_err(std::io::Error::other)?;
            }
            retained.extend_from_slice(bytes);
        }
    }
    if let (Some((prior, _)), Some(pending)) = (hash, pending_hash) {
        *prior = pending;
    }
    Ok(observed)
}

fn apply_changed_file_content(change: &mut ChangeEvidence, observed: ChangedFileRead) {
    if change.content_state == ChangeContentState::TooLarge {
        change.after_text = None;
    } else if observed.byte_count > MAX_CHANGE_TEXT_BYTES as u64 {
        change.after_text = None;
        if change.added_lines.is_empty() && change.removed_lines.is_empty() {
            change.content_state = ChangeContentState::TooLarge;
        }
    } else if let Some(bytes) = observed.captured {
        let text = (!bytes.contains(&0))
            .then(|| String::from_utf8(bytes).ok())
            .flatten();
        change.content_state = if text.is_some() {
            ChangeContentState::Text
        } else {
            ChangeContentState::Binary
        };
        change.after_text = text;
    }
}

#[cfg(test)]
mod changed_file_stream_tests {
    use super::*;
    use std::io::{Error, ErrorKind};

    struct InterruptedThenLateError(usize);

    impl Read for InterruptedThenLateError {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            self.0 += 1;
            match self.0 {
                1 => Err(Error::from(ErrorKind::Interrupted)),
                2..=20 => {
                    buffer.fill(42);
                    Ok(buffer.len())
                }
                _ => Err(Error::from(ErrorKind::PermissionDenied)),
            }
        }
    }

    #[test]
    fn late_change_read_failure_does_not_commit_path_prefix_or_partial_content() {
        let mut hash = Sha256::new();
        hash.update(b"previous complete entry");
        let expected = hash.clone().finalize();
        let mut block = [0; CHANGE_FILE_BLOCK_BYTES];
        let error = read_changed_file(
            InterruptedThenLateError(0),
            &mut block,
            true,
            Some((&mut hash, "file")),
        )
        .err()
        .unwrap();
        assert_eq!(error.kind(), ErrorKind::PermissionDenied);
        assert_eq!(hash.finalize(), expected);
        let error = read_changed_file(InterruptedThenLateError(0), &mut block, false, None)
            .err()
            .unwrap();
        assert_eq!(error.kind(), ErrorKind::PermissionDenied);
    }

    #[test]
    fn change_read_retains_only_eligible_text_but_hashes_the_full_stream() {
        let limit = vec![b'a'; MAX_CHANGE_TEXT_BYTES];
        let mut block = [0; CHANGE_FILE_BLOCK_BYTES];
        let exact = read_changed_file(limit.as_slice(), &mut block, true, None).unwrap();
        let retained = exact.captured.unwrap();
        assert_eq!(retained, limit);
        assert_eq!(retained.capacity(), MAX_CHANGE_TEXT_BYTES);
        let large = limit.repeat(32);
        let mut hash = Sha256::new();
        let observed = read_changed_file(
            large.as_slice(),
            &mut block,
            true,
            Some((&mut hash, "large")),
        )
        .unwrap();
        assert_eq!(observed.byte_count, large.len() as u64);
        assert!(observed.captured.is_none());
        let mut expected = Sha256::new();
        expected.update(b"large\0");
        expected.update(&large);
        assert_eq!(hash.finalize(), expected.finalize());
    }
}

fn change_kind_name(kind: &ChangeKind) -> &'static str {
    match kind {
        ChangeKind::Added => "added",
        ChangeKind::Modified => "modified",
        ChangeKind::Deleted => "deleted",
        ChangeKind::Renamed => "renamed",
        ChangeKind::Copied => "copied",
        ChangeKind::Unknown => "unknown",
    }
}

fn diff_path(value: &str, prefix: &str) -> Option<String> {
    let value = value.strip_prefix(prefix)?;
    if value == "/dev/null" {
        return None;
    }
    normalize_changed_paths([value]).into_iter().next()
}

fn push_bounded(
    target: &mut Vec<String>,
    value: &str,
    state: &mut ChangeContentState,
    retained: &mut usize,
) {
    if retained.saturating_add(value.len()) > MAX_CHANGE_TEXT_BYTES {
        target.clear();
        *retained = MAX_CHANGE_TEXT_BYTES.saturating_add(1);
        *state = ChangeContentState::TooLarge;
    } else {
        target.push(value.to_owned());
        *retained += value.len();
    }
}

fn apply_patch_facts(
    patch: &str,
    evidence: &mut BTreeMap<String, ChangeEvidence>,
    diff_header_paths: Option<&[String]>,
) {
    let mut previous_path = None;
    let mut current_path = None;
    let mut retained_bytes = BTreeMap::<String, usize>::new();
    let mut hunk_counts = BTreeMap::<String, usize>::new();
    let mut current_hunk = None;
    let mut after_line = None;
    let mut diff_header_index = 0;
    for line in patch.lines() {
        if line.starts_with("diff --git ") {
            current_path =
                diff_header_paths.and_then(|paths| paths.get(diff_header_index).cloned());
            diff_header_index = diff_header_index.saturating_add(1);
            previous_path = current_path.clone();
            current_hunk = None;
            after_line = None;
        } else if let Some(path) = diff_path(line, "--- a/") {
            previous_path = Some(path);
        } else if line == "--- /dev/null" {
            previous_path = None;
        } else if let Some(path) = diff_path(line, "+++ b/") {
            current_path = Some(path);
        } else if line == "+++ /dev/null" {
            current_path = previous_path.clone();
        } else if let Some(path) = current_path.as_ref()
            && line.starts_with("@@ ")
        {
            after_line = line
                .split_whitespace()
                .find(|part| part.starts_with('+'))
                .and_then(|part| part[1..].split(',').next())
                .and_then(|number| number.parse::<usize>().ok());
            let next = hunk_counts.entry(path.clone()).or_default();
            current_hunk = Some(*next);
            *next = next.saturating_add(1);
        } else if line == "GIT binary patch"
            && let Some(path) = current_path.as_ref()
            && let Some(change) = evidence.get_mut(path)
        {
            change.content_state = ChangeContentState::Binary;
        } else if let Some(path) = current_path.as_ref()
            && let Some(change) = evidence.get_mut(path)
        {
            let retained = retained_bytes.entry(path.clone()).or_default();
            if let Some(added) = line.strip_prefix('+') {
                if let (Some(number), Some(hunk_index)) = (after_line, current_hunk) {
                    change.added_line_origins.push(AddedLineOrigin {
                        after_line: number,
                        hunk_index,
                    });
                    after_line = number.checked_add(1);
                }
                push_bounded(
                    &mut change.added_lines,
                    added,
                    &mut change.content_state,
                    retained,
                );
            } else if let Some(removed) = line.strip_prefix('-') {
                push_bounded(
                    &mut change.removed_lines,
                    removed,
                    &mut change.content_state,
                    retained,
                );
            } else if line.starts_with(' ') {
                after_line = after_line.and_then(|number| number.checked_add(1));
            }
        }
    }
    for change in evidence.values_mut() {
        let patch_bytes = change
            .added_lines
            .iter()
            .chain(change.removed_lines.iter())
            .map(String::len)
            .sum::<usize>();
        if retained_bytes
            .get(&change.path)
            .is_some_and(|retained| *retained <= MAX_CHANGE_TEXT_BYTES)
            && patch_bytes <= MAX_CHANGE_TEXT_BYTES
            && (!change.added_lines.is_empty() || !change.removed_lines.is_empty())
        {
            change.content_state = ChangeContentState::Text;
        }
    }
}

fn is_ai_path(path: &[u8]) -> bool {
    path == b".ai" || path.starts_with(b".ai/")
}

fn digest(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("sha256:{}", hex::encode(hasher.finalize()))
}
pub fn normalize_changed_paths<I, S>(paths: I) -> Vec<String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut normalized = paths
        .into_iter()
        .map(|path| {
            let mut parts = Vec::new();
            for component in Path::new(path.as_ref()).components() {
                match component {
                    Component::CurDir | Component::RootDir | Component::Prefix(_) => {}
                    Component::ParentDir => {
                        parts.pop();
                    }
                    Component::Normal(value) => parts.push(value.to_string_lossy().into_owned()),
                }
            }
            parts.join("/")
        })
        .collect::<Vec<_>>();
    normalized.sort();
    normalized.dedup();
    normalized
}

#[cfg(test)]
mod path_introduction_tests {
    use super::{GitError, GitRepository, PATH_INTRODUCTION_OUTPUT_LIMIT};
    use std::{fs, path::Path, process::Command, time::Duration};

    fn git(root: &Path, args: &[&str]) -> Vec<u8> {
        let output = Command::new("git")
            .args(["-C"])
            .arg(root)
            .args(args)
            .output()
            .expect("git command");
        assert!(
            output.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        output.stdout
    }

    fn commit(root: &Path, message: &str) -> String {
        git(
            root,
            &[
                "-c",
                "user.name=fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "commit",
                "-qm",
                message,
            ],
        );
        String::from_utf8(git(root, &["rev-parse", "HEAD"]))
            .expect("commit OID")
            .trim()
            .to_owned()
    }

    fn repository_with_introduced_file() -> (tempfile::TempDir, String, String) {
        let directory = tempfile::tempdir().expect("temporary repository");
        let root = directory.path();
        git(root, &["init", "-q"]);
        git(root, &["config", "user.name", "fixture"]);
        git(root, &["config", "user.email", "fixture@example.invalid"]);
        fs::write(root.join("README.md"), "base\n").expect("base file");
        git(root, &["add", "--", "README.md"]);
        let base = commit(root, "base");
        fs::create_dir_all(root.join("records")).expect("records directory");
        fs::write(root.join("records/safe.json"), b"first bytes\n").expect("record file");
        git(root, &["add", "--", "records/safe.json"]);
        commit(root, "introduce record");
        fs::write(root.join("README.md"), "later head\n").expect("later README");
        git(root, &["add", "--", "README.md"]);
        let head = commit(root, "advance head");
        (directory, base, head)
    }

    fn repository_with_merge_introduced_file() -> (tempfile::TempDir, String, String) {
        let directory = tempfile::tempdir().expect("temporary repository");
        let root = directory.path();
        git(root, &["init", "-q"]);
        git(root, &["config", "user.name", "fixture"]);
        git(root, &["config", "user.email", "fixture@example.invalid"]);
        fs::write(root.join("README.md"), "base\n").expect("base file");
        git(root, &["add", "--", "README.md"]);
        let base = commit(root, "base");

        git(root, &["checkout", "-qb", "left"]);
        fs::write(root.join("left.txt"), "left\n").expect("left file");
        git(root, &["add", "--", "left.txt"]);
        commit(root, "left change");

        git(root, &["checkout", "-qb", "right", &base]);
        fs::write(root.join("right.txt"), "right\n").expect("right file");
        git(root, &["add", "--", "right.txt"]);
        commit(root, "right change");

        git(root, &["checkout", "--quiet", "left"]);
        git(root, &["merge", "--no-commit", "--no-ff", "right"]);
        let path = "records/activation.json";
        fs::create_dir_all(root.join("records")).expect("record directory");
        fs::write(root.join(path), b"merge-introduced activation\n").expect("record file");
        git(root, &["add", "--", path]);
        let merge = commit(root, "merge introduces activation record");
        (directory, base, merge)
    }

    fn repository_with_file_from_one_merge_parent() -> (tempfile::TempDir, String, String) {
        let directory = tempfile::tempdir().expect("temporary repository");
        let root = directory.path();
        git(root, &["init", "-q"]);
        git(root, &["config", "user.name", "fixture"]);
        git(root, &["config", "user.email", "fixture@example.invalid"]);
        fs::write(root.join("README.md"), "base\n").expect("base file");
        git(root, &["add", "--", "README.md"]);
        let base = commit(root, "base");

        git(root, &["checkout", "-qb", "left"]);
        fs::create_dir_all(root.join("records")).expect("record directory");
        fs::write(root.join("records/activation.json"), b"side-introduced\n").expect("record file");
        git(root, &["add", "--", "records/activation.json"]);
        let introduction = commit(root, "left introduces activation record");

        git(root, &["checkout", "-qb", "right", &base]);
        fs::write(root.join("right.txt"), "right\n").expect("right file");
        git(root, &["add", "--", "right.txt"]);
        commit(root, "right change");

        git(root, &["checkout", "--quiet", "left"]);
        git(root, &["merge", "--no-commit", "--no-ff", "right"]);
        let merge = commit(root, "merge file from left parent");
        (directory, introduction, merge)
    }

    #[test]
    fn first_path_introduction_reads_the_literal_path_from_its_first_commit() {
        let directory = tempfile::tempdir().expect("temporary repository");
        let root = directory.path();
        git(root, &["init", "-q"]);
        git(root, &["config", "user.name", "fixture"]);
        git(root, &["config", "user.email", "fixture@example.invalid"]);
        let relative = "records/[activation]*.json";
        let path = root.join(relative);
        fs::create_dir_all(path.parent().expect("record parent")).expect("record directory");
        fs::write(&path, b"historical activation record\n").expect("first bytes");
        git(root, &["add", "--", ":(literal)records/[activation]*.json"]);
        let first_revision = commit(root, "add activation record");

        fs::write(&path, b"later working-tree version\n").expect("modify record");
        git(root, &["add", "--", ":(literal)records/[activation]*.json"]);
        let head = commit(root, "modify record later");
        git(root, &["checkout", "--detach", "--quiet", &head]);

        let expected_blob = String::from_utf8(git(
            root,
            &["rev-parse", &format!("{first_revision}:{relative}")],
        ))
        .expect("blob OID");
        let repository = GitRepository::discover(root).expect("discover repository");
        let introduction = repository
            .first_path_introduction_bounded(&head, relative)
            .expect("find first literal-path introduction");

        assert_eq!(introduction.revision, first_revision);
        assert_eq!(introduction.blob_oid, expected_blob.trim());
        assert_eq!(introduction.bytes, b"historical activation record\n");
    }

    #[test]
    fn first_path_introduction_can_be_a_root_commit() {
        let directory = tempfile::tempdir().expect("temporary repository");
        let root = directory.path();
        git(root, &["init", "-q"]);
        git(root, &["config", "user.name", "fixture"]);
        git(root, &["config", "user.email", "fixture@example.invalid"]);
        fs::create_dir_all(root.join("records")).expect("record directory");
        fs::write(root.join("records/activation.json"), b"root activation\n").expect("record file");
        git(root, &["add", "--", "records/activation.json"]);
        let head = commit(root, "root adds activation record");

        let repository = GitRepository::discover(root).expect("discover repository");
        let introduction = repository
            .first_path_introduction_bounded(&head, "records/activation.json")
            .expect("find root-commit introduction");

        assert_eq!(introduction.revision, head);
        assert_eq!(introduction.bytes, b"root activation\n");
    }

    #[test]
    fn first_path_introduction_in_a_merge_is_found_when_absent_from_every_parent() {
        let (directory, _base, merge) = repository_with_merge_introduced_file();
        let repository = GitRepository::discover(directory.path()).expect("discover repository");
        let introduction = repository
            .first_path_introduction_bounded(&merge, "records/activation.json")
            .expect("find file introduced by the merge commit");

        assert_eq!(introduction.revision, merge);
        assert_eq!(introduction.bytes, b"merge-introduced activation\n");
    }

    #[test]
    fn merge_introduction_followed_by_delete_and_readd_is_ambiguous() {
        let (directory, _base, _merge) = repository_with_merge_introduced_file();
        let root = directory.path();
        git(root, &["rm", "--", "records/activation.json"]);
        commit(root, "delete merge-introduced activation");
        fs::create_dir_all(root.join("records")).expect("recreate record directory");
        fs::write(
            root.join("records/activation.json"),
            b"replacement activation\n",
        )
        .expect("reintroduced record");
        git(root, &["add", "--", "records/activation.json"]);
        let head = commit(root, "re-add activation record");

        let repository = GitRepository::discover(root).expect("discover repository");
        assert!(matches!(
            repository.first_path_introduction_bounded(&head, "records/activation.json"),
            Err(GitError::AmbiguousPathIntroduction { count: 2 })
        ));
    }

    #[test]
    fn merge_does_not_reintroduce_a_file_already_present_in_one_parent() {
        let (directory, introduction, merge) = repository_with_file_from_one_merge_parent();
        let repository = GitRepository::discover(directory.path()).expect("discover repository");
        let result = repository
            .first_path_introduction_bounded(&merge, "records/activation.json")
            .expect("find the side-branch introduction without counting the merge");

        assert_eq!(result.revision, introduction);
        assert_eq!(result.bytes, b"side-introduced\n");
    }

    #[test]
    fn path_introduction_rejects_invalid_paths_stale_head_and_missing_path() {
        let (directory, base, head) = repository_with_introduced_file();
        let repository = GitRepository::discover(directory.path()).expect("discover repository");
        for invalid in [
            "../outside.json",
            "/absolute.json",
            "records//empty.json",
            "records/./dot.json",
            "records/..\\outside.json",
            "C:\\outside.json",
        ] {
            assert!(
                matches!(
                    repository.first_path_introduction_bounded(&head, invalid),
                    Err(GitError::InvalidLiteralPath(_))
                ),
                "invalid path was accepted: {invalid}"
            );
        }
        assert!(matches!(
            repository.first_path_introduction_bounded(&base, "records/safe.json"),
            Err(GitError::HeadChanged { .. })
        ));
        assert!(matches!(
            repository.first_path_introduction_bounded(&head, "records/absent.json"),
            Err(GitError::PathNotIntroduced(_))
        ));
    }

    #[test]
    fn path_introduction_rejects_shallow_history_and_both_resource_limits() {
        let (directory, _, head) = repository_with_introduced_file();
        let root = directory.path();
        let repository = GitRepository::discover(root).expect("discover repository");
        assert!(matches!(
            repository.first_path_introduction_with_limits(
                &head,
                "records/safe.json",
                1,
                10,
                Duration::from_secs(1),
            ),
            Err(GitError::OutputLimitExceeded { limit: 1 })
        ));
        assert!(matches!(
            repository.first_path_introduction_with_limits(
                &head,
                "records/safe.json",
                PATH_INTRODUCTION_OUTPUT_LIMIT,
                0,
                Duration::from_secs(1),
            ),
            Err(GitError::HistoryEntryLimitExceeded { count: 1, limit: 0 })
        ));
        fs::write(root.join(".git/shallow"), format!("{head}\n"))
            .expect("mark isolated fixture history shallow");
        assert!(matches!(
            repository.first_path_introduction_bounded(&head, "records/safe.json"),
            Err(GitError::ShallowHistory)
        ));
    }

    #[test]
    fn path_introduction_rejects_delete_and_readd_as_ambiguous() {
        let (directory, _, head_before_readd) = repository_with_introduced_file();
        let root = directory.path();
        git(root, &["rm", "--", "records/safe.json"]);
        commit(root, "delete record");
        fs::create_dir_all(root.join("records")).expect("recreate records directory");
        fs::write(root.join("records/safe.json"), b"re-added bytes\n").expect("re-add file");
        git(root, &["add", "--", "records/safe.json"]);
        let head = commit(root, "re-add record");
        let repository = GitRepository::discover(root).expect("discover repository");
        assert!(matches!(
            repository.first_path_introduction_bounded(&head, "records/safe.json"),
            Err(GitError::AmbiguousPathIntroduction { count: 2 })
        ));
        assert_ne!(head_before_readd, head);
    }
}

#[cfg(test)]
mod scope_path_observation_tests {
    use super::{GitRepository, parse_scope_path_records};
    use std::{fs, path::Path, process::Command};

    fn git(root: &Path, args: &[&str]) -> String {
        let output = Command::new("git")
            .args(args)
            .current_dir(root)
            .output()
            .expect("Git fixture command");
        assert!(output.status.success(), "{args:?}: {output:?}");
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }

    #[test]
    fn scope_path_observation_includes_commit_stage_worktree_and_both_rename_names() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        git(root, &["init", "-q", "-b", "integration"]);
        git(root, &["config", "user.name", "Fixture"]);
        git(root, &["config", "user.email", "fixture@example.invalid"]);
        fs::write(root.join("original"), "rename this\n").unwrap();
        fs::write(root.join("unstaged"), "clean\n").unwrap();
        git(root, &["add", "."]);
        git(root, &["commit", "-qm", "base"]);
        let base = git(root, &["rev-parse", "HEAD"]);
        git(root, &["mv", "original", "renamed"]);
        git(root, &["commit", "-qm", "synthetic rename"]);
        let head = git(root, &["rev-parse", "HEAD"]);
        fs::write(root.join("staged"), "new\n").unwrap();
        git(root, &["add", "staged"]);
        fs::remove_file(root.join("unstaged")).unwrap();
        fs::write(root.join("untracked"), "not staged\n").unwrap();
        let repository = GitRepository::discover(root).unwrap();
        let scope = repository.observe_scope_paths(&base, &head).unwrap();
        assert_eq!(scope.base, base);
        assert_eq!(scope.head, head);
        assert_eq!(scope.committed_paths, ["original", "renamed"]);
        assert_eq!(scope.working_paths, ["staged", "unstaged", "untracked"]);
        assert!(repository.observe_scope_paths(&head, &base).is_err());
        git(root, &["switch", "-qc", "other", &base]);
        git(root, &["commit", "-qm", "separate", "--allow-empty"]);
        let other = git(root, &["rev-parse", "HEAD"]);
        git(root, &["switch", "--detach", "-q", &head]);
        assert!(repository.observe_scope_paths(&other, &head).is_err());
    }

    #[test]
    fn scope_path_observation_rejects_incomplete_or_ambiguous_names() {
        assert!(parse_scope_path_records(b"missing-nul", 0, 1).is_err());
        assert!(parse_scope_path_records(b"a\0b\0", 0, 1).is_err());
        assert!(parse_scope_path_records(b"root\\ambiguous\0", 0, 1).is_err());
        assert!(parse_scope_path_records(b" leading-space\0", 0, 1).is_err());
        assert!(parse_scope_path_records(b"R  old\0new\0", 3, 10).is_err());
    }
}
