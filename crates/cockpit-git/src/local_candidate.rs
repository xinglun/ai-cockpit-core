use super::*;

#[path = "local_candidate/scope_rule.rs"]
mod scope_rule;
use scope_rule::candidate_source_path_allowed;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalStagedCandidate {
    pub topology: GitTopology,
    pub branch_ref: String,
    pub parent: String,
    pub index_digest: String,
    pub staged_paths: Vec<String>,
}

const CONFIGURED_RULE_PATH: &str = ".ai/governance/rules.toml";

#[derive(Clone, Copy)]
enum CandidateBoundary {
    OrdinaryMaterial,
    ConfiguredProjectRule,
}

impl CandidateBoundary {
    fn accepts(self, path: &str) -> bool {
        candidate_source_path_allowed!(
            matches!(self, Self::ConfiguredProjectRule),
            is_ai_path(path.as_bytes()),
            path == CONFIGURED_RULE_PATH
        )
    }

    fn accepts_new_mode(self, mode: &str) -> bool {
        match self {
            Self::OrdinaryMaterial => true,
            Self::ConfiguredProjectRule => mode == "100644",
        }
    }
}

pub struct LocalConfiguredRuleCandidate(LocalStagedCandidate);

impl LocalConfiguredRuleCandidate {
    pub fn observed(&self) -> &LocalStagedCandidate {
        &self.0
    }
}

pub struct LocalConfiguredRuleFreeze<'a> {
    pub candidate: &'a LocalConfiguredRuleCandidate,
    pub identity: &'a LocalCandidateIdentity,
    pub primary: &'a Path,
    pub commit_message: &'a str,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LocalCandidateIdentity {
    pub author: String,
    pub committer: String,
}

pub struct LocalCandidateFreeze<'a> {
    pub candidate: &'a LocalStagedCandidate,
    pub identity: &'a LocalCandidateIdentity,
    pub primary: &'a Path,
    pub commit_message: &'a str,
    pub prepared: Option<(&'a str, &'a str)>,
}

pub struct LocalCandidateReadback<'a> {
    pub expected_branch: &'a str,
    pub revision: &'a str,
    pub parent: &'a str,
    pub tree: &'a str,
    pub identity: &'a LocalCandidateIdentity,
    pub index_digest: &'a str,
    pub message: &'a str,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalCandidateCommit {
    pub revision: String,
    pub replayed: bool,
}

pub type LocalFileIdentity = fn(&std::fs::File) -> std::io::Result<[u64; 2]>;

fn same_local_file_object(path: &Path, owner: [u64; 2], identity: LocalFileIdentity) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|metadata| metadata.file_type().is_file())
        && std::fs::File::open(path)
            .and_then(|file| identity(&file))
            .is_ok_and(|actual| actual == owner)
        && std::fs::symlink_metadata(path).is_ok_and(|metadata| metadata.file_type().is_file())
}

#[derive(Clone, Copy)]
pub struct LocalCandidateReservation<'a> {
    pub plan_digest: &'a str,
    pub file_identity: LocalFileIdentity,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LocalCandidateReservationCleanup {
    Settled,
    ForeignLockPreserved,
    OwnershipUnverified,
}

const CANDIDATE_LOCK_NAMES: [&str; 3] = ["locked", "HEAD.lock", "index.lock"];

struct CandidateGitLocks {
    owner: std::fs::File,
    owner_id: [u64; 2],
    identity: LocalFileIdentity,
    marker: PathBuf,
    content: Vec<u8>,
    held: Vec<PathBuf>,
}

impl CandidateGitLocks {
    fn owns(&self, path: &Path) -> bool {
        use std::io::{Seek, SeekFrom};
        if !same_local_file_object(path, self.owner_id, self.identity) {
            return false;
        }
        let mut owner = &self.owner;
        let mut content = Vec::new();
        owner
            .seek(SeekFrom::Start(0))
            .and_then(|_| owner.take(129).read_to_end(&mut content))
            .is_ok()
            && content == self.content
    }

    fn still_held(&self) -> bool {
        self.owns(&self.marker) && self.held.iter().all(|path| self.owns(path))
    }

    fn open(
        git_dir: &Path,
        reservation: LocalCandidateReservation<'_>,
        create: bool,
    ) -> Result<Option<Self>, GitError> {
        if !reservation
            .plan_digest
            .strip_prefix("sha256:")
            .is_some_and(|hex| hex.len() == 64 && hex.bytes().all(|byte| byte.is_ascii_hexdigit()))
        {
            return Err(local_candidate_error(
                "invalid candidate reservation plan digest",
            ));
        }
        let marker = git_dir.join("cockpit-local-candidate.owner");
        let open = || {
            std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(&marker)
        };
        let owner = match std::fs::symlink_metadata(&marker) {
            Ok(metadata) if metadata.file_type().is_file() && metadata.len() <= 128 => open(),
            Ok(_) => {
                return Err(local_candidate_error(
                    "candidate lock ownership marker is not a regular local file",
                ));
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound && !create => {
                return Ok(None);
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                std::fs::OpenOptions::new()
                    .read(true)
                    .write(true)
                    .create_new(true)
                    .open(&marker)
            }
            Err(error) => Err(error),
        }
        .map_err(|_| {
            local_candidate_error(
                "cannot open candidate lock ownership marker; retry the same plan",
            )
        })?;
        owner.try_lock().map_err(|_| {
            local_candidate_error(
                "another candidate process owns this worktree; retry the same plan",
            )
        })?;
        let identity = reservation.file_identity;
        let owner_id = identity(&owner).map_err(|_| {
            local_candidate_error("this filesystem cannot prove ownership of the Git lock object")
        })?;
        if owner_id[1] == 0 || !same_local_file_object(&marker, owner_id, identity) {
            return Err(local_candidate_error(
                "the candidate lock owner object is unconfirmed; preserve separate Git locks",
            ));
        }
        Ok(Some(Self {
            owner,
            owner_id,
            identity,
            marker,
            content: format!("cockpit-material-candidate-v2:{}", reservation.plan_digest)
                .into_bytes(),
            held: Vec::new(),
        }))
    }

    fn existing(&self, git_dir: &Path) -> Result<(Vec<PathBuf>, Vec<PathBuf>), GitError> {
        let mut owned = Vec::new();
        let mut vacant = Vec::new();
        let marker_matches = self.owns(&self.marker);
        for name in CANDIDATE_LOCK_NAMES {
            let path = git_dir.join(name);
            match std::fs::symlink_metadata(&path) {
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => vacant.push(path),
                Ok(_) if marker_matches && self.owns(&path) => owned.push(path),
                _ => {
                    return Err(local_candidate_error(
                        "the worktree, HEAD or index has a separate or unverified Git lock; preserve it and resume the owning operation",
                    ));
                }
            }
        }
        Ok((owned, vacant))
    }

    fn acquire(
        git_dir: &Path,
        reservation: LocalCandidateReservation<'_>,
    ) -> Result<Self, GitError> {
        use std::io::{Seek, SeekFrom};
        let mut locks = Self::open(git_dir, reservation, true)?
            .ok_or_else(|| local_candidate_error("candidate lock marker is unavailable"))?;
        let (owned, vacant) = locks.existing(git_dir)?;
        if !locks.owns(&locks.marker) {
            locks
                .owner
                .set_len(0)
                .and_then(|()| locks.owner.seek(SeekFrom::Start(0)).map(|_| ()))
                .and_then(|()| locks.owner.write_all(&locks.content))
                .and_then(|()| locks.owner.sync_all())
                .map_err(|_| {
                    local_candidate_error("candidate lock marker could not be made durable")
                })?;
        }
        locks.held = owned;
        for path in vacant {
            std::fs::hard_link(&locks.marker, &path)
                .map_err(|_| local_candidate_error("Git holds a conflicting lock or the worktree does not support safe lock ownership"))?;
            if !locks.owns(&path) {
                return Err(local_candidate_error(
                    "Git lock does not identify the held owner object; leave it untouched",
                ));
            }
            locks.held.push(path);
        }
        Ok(locks)
    }

    fn reconcile(
        git_dir: &Path,
        reservation: LocalCandidateReservation<'_>,
        reobserve: impl FnOnce() -> Result<bool, GitError>,
    ) -> Result<LocalCandidateReservationCleanup, GitError> {
        let mut present = false;
        for name in CANDIDATE_LOCK_NAMES {
            match std::fs::symlink_metadata(git_dir.join(name)) {
                Ok(_) => present = true,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(_) => return Ok(LocalCandidateReservationCleanup::OwnershipUnverified),
            }
        }
        if !present {
            return Ok(LocalCandidateReservationCleanup::Settled);
        }
        let Some(locks) = Self::open(git_dir, reservation, false)? else {
            return Ok(LocalCandidateReservationCleanup::OwnershipUnverified);
        };
        let may_have_owned_locks = CANDIDATE_LOCK_NAMES.iter().any(|name| {
            same_local_file_object(&git_dir.join(name), locks.owner_id, locks.identity)
        });
        if !may_have_owned_locks {
            return Ok(LocalCandidateReservationCleanup::ForeignLockPreserved);
        }
        let (owned, _) = locks.existing(git_dir)?;
        if !reobserve()? {
            return Ok(LocalCandidateReservationCleanup::OwnershipUnverified);
        }
        for path in owned.into_iter().rev() {
            if !locks.owns(&path) {
                return Err(local_candidate_error(
                    "candidate Git lock changed before recovery; preserve it and retry the same plan",
                ));
            }
            std::fs::remove_file(path).map_err(|_| local_candidate_error(
                "the exact candidate was published, but its abandoned Git lock could not be released; retry the same plan",
            ))?;
        }
        Ok(LocalCandidateReservationCleanup::Settled)
    }
}

impl Drop for CandidateGitLocks {
    fn drop(&mut self) {
        for name in CANDIDATE_LOCK_NAMES.into_iter().rev() {
            if let Some(path) = self
                .held
                .iter()
                .find(|path| path.file_name() == Some(name.as_ref()))
                && self.owns(path)
            {
                let _ = std::fs::remove_file(path);
            }
        }
        let _ = self.owner.unlock();
    }
}

const LOCAL_CANDIDATE_GIT_OUTPUT_LIMIT: usize = 16 * 1024 * 1024;

fn local_candidate_error(reason: &'static str) -> GitError {
    GitError::Command(reason.into())
}

impl GitRepository {
    fn require_candidate_without_active_filters(&self) -> Result<(), GitError> {
        let filters = self.output_bounded(
            [
                "config",
                "--includes",
                "--name-only",
                "--get-regexp",
                r"^filter\..*\.(clean|smudge|process)$",
            ],
            65536,
        )?;
        if filters.exit_code == Some(1) && filters.stdout.is_empty() && filters.stderr.is_empty() {
            return Ok(());
        }
        if !filters.success {
            return Err(command_error(&filters.stderr));
        }
        let listed = self.output_bounded(
            ["ls-files", "--cached", "-z"],
            LOCAL_CANDIDATE_GIT_OUTPUT_LIMIT,
        )?;
        if !listed.success {
            return Err(command_error(&listed.stderr));
        }
        let paths = listed
            .stdout
            .split(|byte| *byte == 0)
            .filter(|item| !item.is_empty())
            .map(|path| std::str::from_utf8(path).map_err(|_| GitError::InvalidUtf8))
            .collect::<Result<Vec<_>, _>>()?;
        if paths.len() > 4096 || paths.iter().any(|path| path.len() > 1024) {
            return Err(local_candidate_error(
                "configured filters require too many paths to inspect safely",
            ));
        }
        let timeout = Duration::from_secs(10);
        let deadline = Instant::now() + timeout;
        for cached in [false, true] {
            for group in paths.chunks(16) {
                let mut args = vec!["check-attr".into(), "-z".into()];
                if cached {
                    args.push("--cached".into());
                }
                args.extend(["filter".into(), "--".into()]);
                args.extend(group.iter().map(|path| OsString::from(*path)));
                let result = self.output_bounded_args_until(
                    "candidate_filters",
                    &args,
                    65536,
                    deadline,
                    timeout,
                )?;
                let fields = result
                    .stdout
                    .strip_suffix(&[0])
                    .map(|bytes| bytes.split(|byte| *byte == 0).collect::<Vec<_>>())
                    .unwrap_or_default();
                if !result.success
                    || fields.len() != group.len() * 3
                    || fields
                        .as_chunks::<3>()
                        .0
                        .iter()
                        .zip(group.iter())
                        .any(|(fields, path)| {
                            fields[0] != path.as_bytes()
                                || fields[1] != b"filter"
                                || !matches!(fields[2], b"unspecified" | b"unset")
                        })
                {
                    return Err(local_candidate_error(
                        "an active Git source filter requires the established external Git workflow; no filter was bypassed",
                    ));
                }
            }
        }
        Ok(())
    }

    fn exact_candidate_delta_paths(
        &self,
        parent: &str,
        tree: Option<&str>,
        boundary: CandidateBoundary,
    ) -> Result<Vec<String>, GitError> {
        if !valid_commit_oid(parent) || tree.is_some_and(|tree| !valid_commit_oid(tree)) {
            return Err(local_candidate_error(
                "candidate delta has an invalid object ID",
            ));
        }
        let output = if let Some(tree) = tree {
            self.output_bounded(
                [
                    "--no-replace-objects",
                    "diff-tree",
                    "--no-commit-id",
                    "--raw",
                    "-r",
                    "--no-renames",
                    "--no-abbrev",
                    "--ignore-submodules=none",
                    "-z",
                    parent,
                    tree,
                    "--",
                ],
                LOCAL_CANDIDATE_GIT_OUTPUT_LIMIT,
            )?
        } else {
            self.output_bounded(
                [
                    "--no-replace-objects",
                    "diff",
                    "--cached",
                    "--raw",
                    "--no-renames",
                    "--no-abbrev",
                    "--ignore-submodules=none",
                    "-z",
                    parent,
                    "--",
                ],
                LOCAL_CANDIDATE_GIT_OUTPUT_LIMIT,
            )?
        };
        if !output.success {
            return Err(command_error(&output.stderr));
        }
        let mut paths = BTreeSet::new();
        let mut records = output
            .stdout
            .strip_suffix(&[0])
            .filter(|bytes| !bytes.is_empty())
            .ok_or_else(|| local_candidate_error("candidate delta is empty or not NUL terminated"))?
            .split(|byte| *byte == 0);
        while let Some(raw) = records.next() {
            let header = std::str::from_utf8(raw).map_err(|_| GitError::InvalidUtf8)?;
            let fields: Vec<_> = header
                .strip_prefix(':')
                .ok_or_else(|| {
                    local_candidate_error("candidate source delta has an unknown record")
                })?
                .split_ascii_whitespace()
                .collect();
            let path = records
                .next()
                .and_then(|path| std::str::from_utf8(path).ok())
                .ok_or_else(|| local_candidate_error("candidate source delta has no valid path"))?;
            if fields.len() != 5
                || !matches!(
                    (fields[0], fields[1], fields[4]),
                    ("000000", "100644" | "100755", "A")
                        | ("100644" | "100755", "000000", "D")
                        | ("100644" | "100755", "100644" | "100755", "M")
                )
                || !valid_commit_oid(fields[2])
                || !valid_commit_oid(fields[3])
                || validate_literal_repo_path(path).is_err()
                || !boundary.accepts(path)
                || !boundary.accepts_new_mode(fields[1])
                || !paths.insert(path.to_owned())
            {
                return Err(local_candidate_error(
                    "candidate delta contains an unsupported mode, Git link, or unrecognized source path",
                ));
            }
        }
        if paths.is_empty() || paths.len() > 256 {
            return Err(local_candidate_error(
                "candidate delta is empty or exceeds the bounded path count",
            ));
        }
        Ok(paths.into_iter().collect())
    }

    pub fn local_staged_candidate(&self) -> Result<LocalStagedCandidate, GitError> {
        self.local_staged_candidate_at(CandidateBoundary::OrdinaryMaterial)
    }

    pub fn local_configured_rule_candidate(
        &self,
    ) -> Result<LocalConfiguredRuleCandidate, GitError> {
        self.local_staged_candidate_at(CandidateBoundary::ConfiguredProjectRule)
            .map(LocalConfiguredRuleCandidate)
    }

    fn local_staged_candidate_at(
        &self,
        boundary: CandidateBoundary,
    ) -> Result<LocalStagedCandidate, GitError> {
        with_read_only_observation(|| {
            self.require_candidate_without_active_filters()?;
            let topology = self.topology()?;
            if topology.kind != GitTopologyKind::LinkedWorktree
                || !topology
                    .git_dir
                    .starts_with(topology.common_dir.join("worktrees"))
            {
                return Err(local_candidate_error(
                    "candidate requires a managed local linked worktree",
                ));
            }
            let branch = topology
                .branch
                .as_deref()
                .filter(|name| {
                    !name.is_empty()
                        && name.len() <= 240
                        && name
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"-_/.".contains(&b))
                })
                .ok_or_else(|| {
                    local_candidate_error("candidate requires a supported local branch")
                })?;
            let branch_ref = format!("refs/heads/{branch}");
            let parent = topology
                .head
                .clone()
                .filter(|value| valid_commit_oid(value))
                .ok_or_else(|| local_candidate_error("candidate requires a committed parent"))?;
            for in_progress in [
                "MERGE_HEAD",
                "CHERRY_PICK_HEAD",
                "REVERT_HEAD",
                "rebase-apply",
                "rebase-merge",
                "sequencer",
                "BISECT_START",
                "sparse-checkout",
            ] {
                match std::fs::symlink_metadata(topology.git_dir.join(in_progress)) {
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                    _ => {
                        return Err(local_candidate_error(
                            "candidate cannot freeze during another Git operation",
                        ));
                    }
                }
            }
            let output = self.output_bounded(
                [
                    "status",
                    "--porcelain=v2",
                    "--branch",
                    "--no-renames",
                    "--ignore-submodules=all",
                    "--untracked-files=all",
                    "-z",
                ],
                LOCAL_CANDIDATE_GIT_OUTPUT_LIMIT,
            )?;
            if !output.success
                || status_v2_head_nul(&output.stdout)?.as_deref() != Some(parent.as_str())
            {
                return Err(local_candidate_error(
                    "candidate branch or source changed during discovery",
                ));
            }
            let mut staged = BTreeSet::new();
            for record in output
                .stdout
                .split(|byte| *byte == 0)
                .filter(|record| !record.is_empty())
            {
                let record = std::str::from_utf8(record).map_err(|_| GitError::InvalidUtf8)?;
                if record.starts_with("# ") {
                    continue;
                }
                if let Some(path) = record.strip_prefix("? ") {
                    if is_ai_path(path.as_bytes()) {
                        continue;
                    }
                    return Err(local_candidate_error(
                        "candidate contains untracked source; decide whether to stage it separately",
                    ));
                }
                let fields = record
                    .strip_prefix("1 ")
                    .ok_or_else(|| {
                        local_candidate_error(
                            "candidate contains an unsupported or unmerged index entry",
                        )
                    })?
                    .splitn(8, ' ')
                    .collect::<Vec<_>>();
                if fields.len() != 8
                    || !matches!(fields[0], "A." | "M." | "D.")
                    || fields[1] != "N..."
                    || !matches!(fields[4], "100644" | "100755" | "000000")
                    || validate_literal_repo_path(fields[7]).is_err()
                    || !boundary.accepts(fields[7])
                    || !boundary.accepts_new_mode(fields[4])
                {
                    return Err(local_candidate_error(
                        "candidate requires only explicitly staged regular source paths",
                    ));
                }
                staged.insert(fields[7].to_owned());
            }
            if staged.is_empty() || staged.len() > 256 {
                return Err(local_candidate_error(
                    "candidate contains no staged paths or exceeds the path bound",
                ));
            }
            let flags = self.index_flags_bounded(LOCAL_CANDIDATE_GIT_OUTPUT_LIMIT)?;
            if !flags.success
                || flags
                    .stdout
                    .split(|byte| *byte == 0)
                    .filter(|item| !item.is_empty())
                    .any(|item| !item.starts_with(b"H "))
            {
                return Err(local_candidate_error(
                    "candidate contains a nonstandard Git index flag",
                ));
            }
            let index = self.output_bounded(
                ["ls-files", "--stage", "-z"],
                LOCAL_CANDIDATE_GIT_OUTPUT_LIMIT,
            )?;
            if !index.success || self.topology()? != topology {
                return Err(local_candidate_error(
                    "candidate worktree changed during discovery",
                ));
            }
            let staged_paths = self.exact_candidate_delta_paths(&parent, None, boundary)?;
            if !staged.iter().eq(staged_paths.iter()) {
                return Err(local_candidate_error(
                    "Git status and the complete staged source delta disagree",
                ));
            }
            Ok(LocalStagedCandidate {
                topology,
                branch_ref,
                parent,
                index_digest: digest(&index.stdout),
                staged_paths,
            })
        })
    }

    fn local_candidate_git(
        &self,
        args: &[&str],
        private_index: Option<&Path>,
    ) -> Result<String, GitError> {
        let mut command = observation_command();
        command
            .args(["-C"])
            .arg(&self.root)
            .args(["--no-replace-objects", "-c", "core.fsmonitor=false"])
            .args(args)
            .env("GIT_OPTIONAL_LOCKS", "0")
            .env("GIT_NO_LAZY_FETCH", "1")
            .env("GIT_TERMINAL_PROMPT", "0");
        if let Some(index) = private_index {
            #[cfg(windows)]
            let index =
                crate::local_transport::canonical_windows_git_operand(index).ok_or_else(|| {
                    local_candidate_error(
                        "private candidate Git index path is not an exact supported local path",
                    )
                })?;
            #[cfg(windows)]
            command.env("GIT_INDEX_FILE", index.as_ref());
            #[cfg(not(windows))]
            command.env("GIT_INDEX_FILE", index);
        }
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        let output = bounded_process_output_with_timeout(
            command,
            LOCAL_CANDIDATE_GIT_OUTPUT_LIMIT,
            Duration::from_secs(15),
        )?;
        if !output.success {
            return Err(command_error(&output.stderr));
        }
        String::from_utf8(output.stdout)
            .map(|value| value.trim().to_owned())
            .map_err(|_| GitError::InvalidUtf8)
    }

    fn candidate_config(&self, key: &str) -> Result<Option<String>, GitError> {
        let output = self.output_bounded(["config", "--includes", "--get", key], 4096)?;
        match output.exit_code {
            Some(1) if output.stdout.is_empty() && output.stderr.is_empty() => Ok(None),
            Some(0) => String::from_utf8(output.stdout)
                .map(|value| Some(value.trim().to_owned()))
                .map_err(|_| GitError::InvalidUtf8),
            _ => Err(command_error(&output.stderr)),
        }
    }

    pub fn local_candidate_identity(
        &self,
        topology: &GitTopology,
    ) -> Result<LocalCandidateIdentity, GitError> {
        if std::env::vars_os().any(|(name, _)| {
            name.to_string_lossy().starts_with("GIT_")
                && !matches!(
                    name.to_str(),
                    Some(
                        "GIT_OPTIONAL_LOCKS"
                            | "GIT_NO_LAZY_FETCH"
                            | "GIT_TERMINAL_PROMPT"
                            | "GIT_PAGER"
                    )
                )
        }) {
            return Err(local_candidate_error(
                "Git environment overrides require the established external Git workflow",
            ));
        }
        if self.candidate_config("core.hooksPath")?.is_some()
            || self
                .candidate_config("commit.gpgsign")?
                .is_some_and(|setting| {
                    setting != "false" && setting != "no" && setting != "0" && setting != "off"
                })
        {
            return Err(local_candidate_error(
                "the configured Git hooks or signing require the established Git workflow; no policy was bypassed",
            ));
        }
        let hooks = topology.common_dir.join("hooks");
        match std::fs::read_dir(hooks) {
            Ok(entries) => {
                for entry in entries {
                    let entry = entry
                        .map_err(|_| local_candidate_error("Git hooks could not be inspected"))?;
                    if !entry.file_name().to_string_lossy().ends_with(".sample") {
                        return Err(local_candidate_error(
                            "this repository has non-default Git hooks; no hook was bypassed",
                        ));
                    }
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return Err(local_candidate_error("Git hooks could not be inspected")),
        }
        let name = self
            .candidate_config("user.name")?
            .filter(|value| !value.is_empty())
            .ok_or_else(|| {
                local_candidate_error("an explicitly configured Git author name is required")
            })?;
        let email = self
            .candidate_config("user.email")?
            .filter(|value| !value.is_empty() && value.contains('@'))
            .ok_or_else(|| {
                local_candidate_error("an explicitly configured Git author email is required")
            })?;
        if name.contains(['<', '>'])
            || email.contains(['<', '>'])
            || name.chars().any(char::is_control)
            || email.chars().any(char::is_control)
        {
            return Err(local_candidate_error(
                "configured Git identity is malformed",
            ));
        }
        let expected = format!("{name} <{email}>");
        for key in ["GIT_AUTHOR_IDENT", "GIT_COMMITTER_IDENT"] {
            let effective = self.local_candidate_git(&["var", key], None)?;
            if !effective
                .strip_prefix(&expected)
                .is_some_and(|suffix| suffix.starts_with(' '))
            {
                return Err(local_candidate_error(
                    "effective Git author or committer differs from explicit settings",
                ));
            }
        }
        Ok(LocalCandidateIdentity {
            author: expected.clone(),
            committer: expected,
        })
    }

    pub fn freeze_local_staged_candidate(
        &self,
        request: LocalCandidateFreeze<'_>,
        reservation: LocalCandidateReservation<'_>,
        persist_prepared: impl FnOnce(&str, &str) -> Result<(), GitError>,
    ) -> Result<LocalCandidateCommit, GitError> {
        self.freeze_local_candidate_at(
            request,
            reservation,
            CandidateBoundary::OrdinaryMaterial,
            persist_prepared,
        )
    }

    pub fn freeze_local_configured_rule(
        &self,
        request: LocalConfiguredRuleFreeze<'_>,
        reservation: LocalCandidateReservation<'_>,
        persist_prepared: impl FnOnce(&str, &str) -> Result<(), GitError>,
    ) -> Result<LocalCandidateCommit, GitError> {
        self.freeze_local_candidate_at(
            LocalCandidateFreeze {
                candidate: request.candidate.observed(),
                identity: request.identity,
                primary: request.primary,
                commit_message: request.commit_message,
                prepared: None,
            },
            reservation,
            CandidateBoundary::ConfiguredProjectRule,
            persist_prepared,
        )
    }

    fn freeze_local_candidate_at(
        &self,
        LocalCandidateFreeze {
            candidate,
            identity,
            primary,
            commit_message,
            prepared,
        }: LocalCandidateFreeze<'_>,
        reservation: LocalCandidateReservation<'_>,
        boundary: CandidateBoundary,
        persist_prepared: impl FnOnce(&str, &str) -> Result<(), GitError>,
    ) -> Result<LocalCandidateCommit, GitError> {
        with_read_only_observation(|| {
            if candidate.topology.kind != GitTopologyKind::LinkedWorktree
                || commit_message.trim().is_empty()
                || commit_message.len() > 2048
                || commit_message.contains('\0')
                || !self
                    .root
                    .canonicalize()
                    .is_ok_and(|current| current == candidate.topology.worktree_path)
            {
                return Err(local_candidate_error(
                    "invalid local candidate commit inputs",
                ));
            }
            let primary = GitRepository::discover(primary)?;
            let primary_topology = primary.topology()?;
            if primary_topology.kind != GitTopologyKind::PrimaryWorktree
                || primary_topology.common_dir != candidate.topology.common_dir
                || primary_topology.branch.as_deref() == candidate.topology.branch.as_deref()
                || primary.local_candidate_identity(&primary_topology)? != *identity
            {
                return Err(local_candidate_error(
                    "cannot update the primary checkout or a foreign branch",
                ));
            }
            let locks = CandidateGitLocks::acquire(&candidate.topology.git_dir, reservation)?;
            if self.local_staged_candidate_at(boundary)? != *candidate
                || self.local_candidate_identity(&candidate.topology)? != *identity
                || primary.topology()? != primary_topology
                || primary.local_candidate_identity(&primary_topology)? != *identity
            {
                return Err(local_candidate_error(
                    "candidate source, identity, or checkout changed; refresh the plan",
                ));
            }
            let source_index = candidate.topology.git_dir.join("index");
            let index_meta = std::fs::symlink_metadata(&source_index)
                .map_err(|_| local_candidate_error("local Git index is unavailable"))?;
            if !index_meta.file_type().is_file()
                || index_meta.len() > LOCAL_CANDIDATE_GIT_OUTPUT_LIMIT as u64
            {
                return Err(local_candidate_error(
                    "local Git index is not a bounded regular file",
                ));
            }
            let mut index_bytes = Vec::new();
            std::fs::File::open(&source_index)
                .and_then(|file| {
                    file.take(LOCAL_CANDIDATE_GIT_OUTPUT_LIMIT as u64 + 1)
                        .read_to_end(&mut index_bytes)
                })
                .map_err(|_| local_candidate_error("local Git index is not readable"))?;
            if index_bytes.len() > LOCAL_CANDIDATE_GIT_OUTPUT_LIMIT {
                return Err(local_candidate_error(
                    "local Git index exceeds the candidate bound",
                ));
            }
            let temporary_index = candidate.topology.git_dir.join(format!(
                "cockpit-candidate-index-{}",
                std::time::SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos()
            ));
            let mut copy = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temporary_index)
                .map_err(|_| {
                    local_candidate_error("cannot open private copy of candidate index")
                })?;
            struct RemoveCandidateIndex(PathBuf);
            impl Drop for RemoveCandidateIndex {
                fn drop(&mut self) {
                    let _ = std::fs::remove_file(&self.0);
                }
            }
            let _cleanup = RemoveCandidateIndex(temporary_index.clone());
            copy.write_all(&index_bytes)
                .map_err(|_| local_candidate_error("cannot copy exact staged index"))?;
            drop(copy);
            let tree = self.local_candidate_git(&["write-tree"], Some(&temporary_index))?;
            if !valid_commit_oid(&tree) {
                return Err(local_candidate_error(
                    "Git returned an invalid candidate tree",
                ));
            }
            if self.candidate_tree_index_digest(&tree)? != candidate.index_digest
                || self.exact_candidate_delta_paths(&candidate.parent, Some(&tree), boundary)?
                    != candidate.staged_paths
            {
                return Err(local_candidate_error(
                    "the locked candidate tree contains a delta outside the exact approved staged paths",
                ));
            }
            let revision = if let Some((revision, prior_tree)) = prepared {
                if tree != prior_tree || !valid_commit_oid(revision) {
                    return Err(local_candidate_error(
                        "prepared commit does not describe the current exact staged tree",
                    ));
                }
                revision.to_owned()
            } else {
                self.local_candidate_git(
                    &[
                        "commit-tree",
                        &tree,
                        "-p",
                        &candidate.parent,
                        "-m",
                        commit_message,
                    ],
                    None,
                )?
            };
            if !valid_commit_oid(&revision) {
                return Err(local_candidate_error(
                    "Git returned an invalid candidate commit",
                ));
            }
            let commit_identity = self.local_candidate_git(
                &[
                    "show",
                    "-s",
                    "--format=%an <%ae>%n%cn <%ce>%n%P%n%T",
                    &revision,
                ],
                None,
            )?;
            let exact = format!(
                "{}
{}
{}
{}",
                identity.author, identity.committer, candidate.parent, tree
            );
            if commit_identity != exact
                || self.local_candidate_git(&["show", "-s", "--format=%B", &revision], None)?
                    != commit_message
                || self.local_staged_candidate_at(boundary)? != *candidate
                || self.local_candidate_identity(&candidate.topology)? != *identity
            {
                return Err(local_candidate_error(
                    "candidate material or effective identity changed; the branch was not updated",
                ));
            }
            persist_prepared(&revision, &tree)?;
            if !locks.still_held()
                || self.local_staged_candidate_at(boundary)? != *candidate
                || self.local_candidate_identity(&candidate.topology)? != *identity
                || primary.topology()? != primary_topology
                || primary.local_candidate_identity(&primary_topology)? != *identity
            {
                return Err(local_candidate_error(
                    "the actual Git ref update context changed; no branch was published",
                ));
            }
            primary.local_candidate_git(
                &[
                    "update-ref",
                    "--no-deref",
                    &candidate.branch_ref,
                    &revision,
                    &candidate.parent,
                ],
                None,
            )?;
            Ok(LocalCandidateCommit {
                revision,
                replayed: false,
            })
        })
    }

    pub fn reconcile_replayed_local_candidate_reservation(
        &self,
        topology: &GitTopology,
        reservation: LocalCandidateReservation<'_>,
    ) -> Result<LocalCandidateReservationCleanup, GitError> {
        self.reconcile_replayed_local_candidate_reservation_with(topology, reservation, || Ok(true))
    }

    pub fn reconcile_replayed_local_candidate_reservation_with(
        &self,
        topology: &GitTopology,
        reservation: LocalCandidateReservation<'_>,
        reobserve: impl FnOnce() -> Result<bool, GitError>,
    ) -> Result<LocalCandidateReservationCleanup, GitError> {
        if topology.kind != GitTopologyKind::LinkedWorktree
            || with_read_only_observation(|| self.topology())? != *topology
        {
            return Err(local_candidate_error(
                "the published candidate worktree changed before reservation recovery",
            ));
        }
        CandidateGitLocks::reconcile(&topology.git_dir, reservation, || {
            Ok(reobserve()? && with_read_only_observation(|| self.topology())? == *topology)
        })
    }

    pub fn observes_exact_local_candidate(
        &self,
        LocalCandidateReadback {
            expected_branch,
            revision,
            parent,
            tree,
            identity,
            index_digest,
            message,
        }: LocalCandidateReadback<'_>,
    ) -> Result<bool, GitError> {
        with_read_only_observation(|| {
            if !valid_commit_oid(revision) || !valid_commit_oid(parent) || !valid_commit_oid(tree) {
                return Err(local_candidate_error(
                    "the prepared candidate contains an invalid Git object ID",
                ));
            }
            let topology = self.topology()?;
            if topology.kind != GitTopologyKind::LinkedWorktree
                || topology.head.as_deref() != Some(revision)
                || topology
                    .branch
                    .as_ref()
                    .is_none_or(|value| format!("refs/heads/{value}") != expected_branch)
            {
                return Ok(false);
            }
            let fact = self.local_candidate_git(
                &[
                    "show",
                    "-s",
                    "--format=%an <%ae>%n%cn <%ce>%n%P%n%T",
                    revision,
                ],
                None,
            )?;
            Ok(fact
                == format!(
                    "{}
{}
{parent}
{tree}",
                    identity.author, identity.committer
                )
                && self.candidate_tree_index_digest(tree)? == index_digest
                && self.local_candidate_git(&["show", "-s", "--format=%B", revision], None)?
                    == message
                && self.topology()? == topology)
        })
    }

    fn candidate_tree_index_digest(&self, tree: &str) -> Result<String, GitError> {
        if !valid_commit_oid(tree) {
            return Err(local_candidate_error("invalid candidate tree identity"));
        }
        let entries = self.output_bounded(
            [
                "--no-replace-objects",
                "ls-tree",
                "--full-tree",
                "-r",
                "-z",
                tree,
            ],
            LOCAL_CANDIDATE_GIT_OUTPUT_LIMIT,
        )?;
        if !entries.success {
            return Err(command_error(&entries.stderr));
        }
        canonical_tree_index_digest(&entries.stdout)
    }
}

pub(super) fn canonical_tree_index_digest(entries: &[u8]) -> Result<String, GitError> {
    let mut index = BTreeMap::new();
    for row in entries
        .split(|byte| *byte == 0)
        .filter(|row| !row.is_empty())
    {
        let offset = row
            .iter()
            .position(|byte| *byte == b'\t')
            .ok_or_else(|| local_candidate_error("candidate tree path could not be identified"))?;
        let header = std::str::from_utf8(&row[..offset]).map_err(|_| GitError::InvalidUtf8)?;
        let header: Vec<_> = header.split_ascii_whitespace().collect();
        if header.len() != 3
            || !valid_commit_oid(header[2])
            || !matches!(
                (header[0], header[1]),
                ("100644" | "100755" | "120000", "blob") | ("160000", "commit")
            )
            || index
                .insert(
                    &row[offset + 1..],
                    format!("{} {} 0\t", header[0], header[2]),
                )
                .is_some()
        {
            return Err(local_candidate_error(
                "candidate tree entries do not match Git index facts",
            ));
        }
    }
    let mut bytes = Vec::new();
    for (path, header) in index {
        bytes.extend_from_slice(header.as_bytes());
        bytes.extend_from_slice(path);
        bytes.push(0);
    }
    Ok(digest(&bytes))
}

#[cfg(test)]
mod local_candidate_index_path_tests {
    use super::GitRepository;
    use std::{fs, process::Command};

    #[test]
    fn canonical_candidate_index_works_with_native_git_lock_creation() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let git = |args: &[&str]| {
            let output = Command::new("git")
                .current_dir(&root)
                .args(args)
                .output()
                .unwrap();
            assert!(output.status.success(), "{args:?}: {output:?}");
        };
        git(&["init", "-qb", "main"]);
        fs::write(root.join("fixture"), "original candidate fixture\n").unwrap();
        git(&["add", "fixture"]);
        git(&[
            "-c",
            "user.name=Synthetic Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-qm",
            "initial fixture",
        ]);
        let repo = GitRepository::discover(&root).unwrap();
        let topology = repo.topology().unwrap();
        let git_dir = topology.git_dir;
        let index = git_dir.join("index");
        let original = fs::read(&index).unwrap();
        let private_name = "cockpit-candidate-index-exact space #%";
        let private = git_dir.join(private_name);
        fs::copy(&index, &private).unwrap();
        let before = fs::read(&private).unwrap();
        assert_eq!(before, original);
        let expected = repo
            .local_candidate_git(&["rev-parse", "HEAD^{tree}"], None)
            .unwrap();
        assert_eq!(
            repo.local_candidate_git(&["write-tree"], Some(&private))
                .unwrap(),
            expected
        );
        assert_eq!(fs::read(&index).unwrap(), original);
        assert!(!git_dir.join(format!("{private_name}.lock")).exists());

        #[cfg(windows)]
        {
            let detected = crate::local_transport::canonical_windows_git_operand(&private).unwrap();
            assert!(detected.as_bytes().get(1..3) == Some(b":/"));
            assert_eq!(
                std::path::Path::new(detected.as_ref())
                    .canonicalize()
                    .unwrap(),
                private
            );
            let missing = git_dir.join("missing-exact-candidate-index");
            let refusal = repo
                .local_candidate_git(&["write-tree"], Some(&missing))
                .unwrap_err();
            assert!(
                refusal.to_string().contains(
                    "private candidate Git index path is not an exact supported local path"
                ),
                "{refusal}"
            );
            assert!(!missing.exists());
            assert!(!git_dir.join("missing-exact-candidate-index.lock").exists());
        }
    }
}

#[cfg(all(test, unix))]
mod local_material_candidate_lock_tests {
    use super::{CandidateGitLocks, GitRepository, LocalCandidateReservation};
    use std::{fs, path::Path, process::Command};

    fn file_object(file: &std::fs::File) -> std::io::Result<[u64; 2]> {
        use std::os::unix::fs::MetadataExt;
        let stat = file.metadata()?;
        Ok([stat.dev(), stat.ino()])
    }

    fn git(root: &Path, args: &[&str]) {
        let output = Command::new("git")
            .args(args)
            .current_dir(root)
            .env("GIT_ALLOW_PROTOCOL", "file")
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
    }

    #[test]
    fn configured_local_candidate_accepts_same_physical_checkout_only() {
        use super::{
            CONFIGURED_RULE_PATH, GitTopologyKind, LocalCandidateReservationCleanup,
            LocalConfiguredRuleFreeze,
        };
        use std::cell::Cell;
        const CHILD: &str = "AI_COCKPIT_TEST_PHYSICAL_CANDIDATE_ROOT_CHILD";
        let fixture_config = std::env::var("GIT_CONFIG_NOSYSTEM").as_deref() == Ok("1")
            && std::env::var("GIT_CONFIG_GLOBAL").as_deref() == Ok("/dev/null");
        let fixture_file_transport = std::env::var("GIT_ALLOW_PROTOCOL").as_deref() == Ok("file");
        if std::env::var_os(CHILD).is_none() && (fixture_config || fixture_file_transport) {
            let home = tempfile::tempdir().unwrap();
            let mut child = Command::new(std::env::current_exe().unwrap());
            child
                .args(["--exact", "local_candidate::local_material_candidate_lock_tests::configured_local_candidate_accepts_same_physical_checkout_only"])
                .env(CHILD, "1")
                .env("HOME", home.path())
                .env("XDG_CONFIG_HOME", home.path());
            if fixture_config {
                child
                    .env_remove("GIT_CONFIG_NOSYSTEM")
                    .env_remove("GIT_CONFIG_GLOBAL");
            }
            if fixture_file_transport {
                child.env_remove("GIT_ALLOW_PROTOCOL");
            }
            let child = child.output().unwrap();
            assert!(child.status.success(), "{child:?}");
            assert!(
                String::from_utf8_lossy(&child.stdout).contains("1 passed; 0 failed"),
                "{child:?}"
            );
            return;
        }
        const PLAN: &str =
            "sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        let primary = base.join("primary");
        let approved_path = base.join("approved");
        let other_path = base.join("other");
        fs::create_dir(&primary).unwrap();
        git(&primary, &["init", "-qb", "main"]);
        for (key, value) in [
            ("user.name", "Synthetic Fixture"),
            ("user.email", "fixture@example.invalid"),
            ("commit.gpgsign", "false"),
            ("core.autocrlf", "false"),
        ] {
            git(&primary, &["config", key, value]);
        }
        fs::create_dir_all(primary.join(".ai/governance")).unwrap();
        fs::write(
            primary.join(CONFIGURED_RULE_PATH),
            "schema_version = 2\nrules = []\n",
        )
        .unwrap();
        git(&primary, &["add", "--", CONFIGURED_RULE_PATH]);
        git(&primary, &["commit", "-qm", "synthetic baseline"]);
        git(
            &primary,
            &["worktree", "add", "-qb", "approved", "../approved", "HEAD"],
        );
        git(
            &primary,
            &["worktree", "add", "-qb", "other", "../other", "HEAD"],
        );
        fs::write(
            approved_path.join(CONFIGURED_RULE_PATH),
            "schema_version = 2\nrules = []\ncases = []\n",
        )
        .unwrap();
        git(&approved_path, &["add", "--", CONFIGURED_RULE_PATH]);
        let discovered = GitRepository::discover(&approved_path).unwrap();
        let approved = discovered.local_configured_rule_candidate().unwrap();
        let topology = &approved.observed().topology;
        assert_eq!(topology.kind, GitTopologyKind::LinkedWorktree);
        assert_eq!(topology.worktree_path, approved_path);
        let primary_repo = GitRepository::discover(&primary).unwrap();
        let identity = primary_repo
            .local_candidate_identity(&primary_repo.topology().unwrap())
            .unwrap();
        let request = || LocalConfiguredRuleFreeze {
            candidate: &approved,
            identity: &identity,
            primary: &primary,
            commit_message: "synthetic configured candidate",
        };
        let reservation = LocalCandidateReservation {
            plan_digest: PLAN,
            file_identity: file_object,
        };
        let other = GitRepository::discover(&other_path).unwrap();
        let other_before = other.topology().unwrap();
        assert_eq!(other_before.common_dir, topology.common_dir);
        let error = other
            .freeze_local_configured_rule(request(), reservation, |_, _| {
                panic!("different checkout must not persist a candidate")
            })
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("invalid local candidate commit inputs"),
            "{error}"
        );
        assert_eq!(other.topology().unwrap(), other_before);
        assert_eq!(discovered.topology().unwrap(), *topology);
        for name in super::CANDIDATE_LOCK_NAMES {
            assert!(!topology.git_dir.join(name).exists());
            assert!(!other_before.git_dir.join(name).exists());
        }
        let alternative = GitRepository {
            root: primary.join("..").join("approved"),
        };
        assert_ne!(alternative.root(), topology.worktree_path);
        assert_eq!(
            alternative.root().canonicalize().unwrap(),
            topology.worktree_path
        );
        let prepared = Cell::new(false);
        let result = alternative
            .freeze_local_configured_rule(request(), reservation, |_, _| {
                assert!(!prepared.replace(true));
                Ok(())
            })
            .unwrap();
        assert!(prepared.get());
        assert_eq!(
            alternative.topology().unwrap().head.as_deref(),
            Some(result.revision.as_str())
        );
        assert_eq!(other.topology().unwrap(), other_before);

        let published = alternative.topology().unwrap();
        let interrupted = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "local_candidate::local_material_candidate_lock_tests::local_candidate_reservation_survives_a_process_exit_without_drop",
            ])
            .env("AI_COCKPIT_TEST_CANDIDATE_RESERVATION_DIR", &published.git_dir)
            .output()
            .unwrap();
        assert_eq!(interrupted.status.code(), Some(69), "{interrupted:?}");
        for name in super::CANDIDATE_LOCK_NAMES {
            assert!(published.git_dir.join(name).is_file());
        }
        assert!(
            other
                .reconcile_replayed_local_candidate_reservation_with(
                    &published,
                    reservation,
                    || { panic!("foreign checkout cannot reobserve or remove this reservation") }
                )
                .unwrap_err()
                .to_string()
                .contains("published candidate worktree changed")
        );
        for name in super::CANDIDATE_LOCK_NAMES {
            assert!(published.git_dir.join(name).is_file());
        }
        let mut outdated = published.clone();
        outdated.head.clone_from(&topology.head);
        assert!(
            alternative
                .reconcile_replayed_local_candidate_reservation_with(&outdated, reservation, || {
                    panic!("stale head cannot reobserve or remove this reservation")
                })
                .unwrap_err()
                .to_string()
                .contains("published candidate worktree changed")
        );
        for name in super::CANDIDATE_LOCK_NAMES {
            assert!(published.git_dir.join(name).is_file());
        }
        let reobserved = Cell::new(false);
        assert_eq!(
            alternative
                .reconcile_replayed_local_candidate_reservation_with(
                    &published,
                    reservation,
                    || {
                        reobserved.set(true);
                        Ok(alternative.topology()? == published)
                    }
                )
                .unwrap(),
            LocalCandidateReservationCleanup::Settled
        );
        assert!(reobserved.get());
        for name in super::CANDIDATE_LOCK_NAMES {
            assert!(!published.git_dir.join(name).exists());
        }
        assert_eq!(alternative.topology().unwrap(), published);
        assert_eq!(other.topology().unwrap(), other_before);
    }

    #[test]
    fn local_candidate_runner_never_lazily_fetches_missing_promisor_objects() {
        let temp = tempfile::tempdir().expect("synthetic Git workspace");
        let remote = temp.path().join("remote");
        let local = temp.path().join("local");
        fs::create_dir(&remote).unwrap();
        fs::create_dir(&local).unwrap();
        git(&remote, &["init", "-qb", "main"]);
        git(&local, &["init", "-qb", "main"]);
        fs::write(remote.join("fixture"), "isolated promisor object\n").unwrap();
        git(&remote, &["add", "fixture"]);
        git(
            &remote,
            &[
                "-c",
                "user.name=Git Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "commit",
                "-qm",
                "synthetic provider object",
            ],
        );
        let blob = Command::new("git")
            .current_dir(&remote)
            .args(["rev-parse", "HEAD:fixture"])
            .output()
            .unwrap();
        assert!(blob.status.success(), "{blob:?}");
        let blob = std::str::from_utf8(&blob.stdout).unwrap().trim();
        git(
            &local,
            &["config", "remote.origin.url", remote.to_str().unwrap()],
        );
        git(&local, &["config", "remote.origin.promisor", "true"]);
        git(
            &local,
            &["config", "remote.origin.partialclonefilter", "blob:none"],
        );
        let repo = GitRepository::discover(&local).unwrap();
        let error = repo
            .local_candidate_git(&["cat-file", "blob", blob], None)
            .expect_err("local-only candidate must not contact a configured promisor");
        assert!(
            error.to_string().contains("promisor")
                || error.to_string().contains("object")
                || error.to_string().contains("bad file"),
            "{error}"
        );
        let control = Command::new("git")
            .current_dir(&local)
            .env("GIT_NO_LAZY_FETCH", "0")
            .args(["-c", "protocol.file.allow=always", "cat-file", "blob", blob])
            .output()
            .unwrap();
        assert!(
            control.status.success(),
            "plain Git could not fetch from the disposable local file remote: {control:?}"
        );
        assert_eq!(control.stdout, b"isolated promisor object\n");
    }

    #[test]
    fn local_candidate_reservation_survives_a_process_exit_without_drop() {
        const CHILD_DIR: &str = "AI_COCKPIT_TEST_CANDIDATE_RESERVATION_DIR";
        const PLAN: &str =
            "sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
        let reservation = LocalCandidateReservation {
            plan_digest: PLAN,
            file_identity: file_object,
        };
        if let Some(directory) = std::env::var_os(CHILD_DIR) {
            let _held = CandidateGitLocks::acquire(Path::new(&directory), reservation).unwrap();
            std::process::exit(69);
        }
        let directory = tempfile::tempdir().unwrap();
        let child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "local_candidate::local_material_candidate_lock_tests::local_candidate_reservation_survives_a_process_exit_without_drop",
            ])
            .env(CHILD_DIR, directory.path())
            .output()
            .unwrap();
        assert_eq!(child.status.code(), Some(69), "{child:?}");
        let locks = super::CANDIDATE_LOCK_NAMES.map(|name| directory.path().join(name));
        let marker = directory.path().join("cockpit-local-candidate.owner");
        let owner = file_object(&fs::File::open(&marker).unwrap()).unwrap();
        let assert_owned_links = || {
            for path in &locks {
                assert_eq!(file_object(&fs::File::open(path).unwrap()).unwrap(), owner);
            }
        };
        let assert_lease_held = || {
            let independent = fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(&marker)
                .unwrap();
            assert!(matches!(
                independent.try_lock(),
                Err(std::fs::TryLockError::WouldBlock)
            ));
        };
        assert_owned_links();

        assert_eq!(
            CandidateGitLocks::reconcile(directory.path(), reservation, || {
                assert_lease_held();
                assert_owned_links();
                Ok(false)
            })
            .unwrap(),
            super::LocalCandidateReservationCleanup::OwnershipUnverified,
        );
        assert_owned_links();

        assert_eq!(
            CandidateGitLocks::reconcile(directory.path(), reservation, || {
                assert_lease_held();
                assert_owned_links();
                Ok(true)
            })
            .unwrap(),
            super::LocalCandidateReservationCleanup::Settled,
        );
        assert!(locks.iter().all(|path| !path.exists()));
        assert_eq!(
            file_object(&fs::File::open(&marker).unwrap()).unwrap(),
            owner
        );

        let foreign_bytes = fs::read(&marker).unwrap();
        fs::write(&locks[0], &foreign_bytes).unwrap();
        let foreign = file_object(&fs::File::open(&locks[0]).unwrap()).unwrap();
        assert_ne!(foreign, owner);
        assert_eq!(
            CandidateGitLocks::reconcile(directory.path(), reservation, || {
                panic!("an independent owner must not enter candidate reobservation")
            })
            .unwrap(),
            super::LocalCandidateReservationCleanup::ForeignLockPreserved,
        );
        assert_eq!(
            file_object(&fs::File::open(&locks[0]).unwrap()).unwrap(),
            foreign
        );
        assert_eq!(fs::read(&locks[0]).unwrap(), foreign_bytes);
        fs::remove_file(&locks[0]).unwrap();
        let retried = CandidateGitLocks::acquire(directory.path(), reservation).unwrap();
        assert!(retried.still_held());
    }

    #[test]
    fn local_candidate_uses_git_locks_and_releases_only_its_abandoned_lock() {
        let temp = tempfile::tempdir().expect("synthetic Git workspace");
        let primary = temp.path().join("primary");
        let linked = temp.path().join("linked");
        fs::create_dir(&primary).unwrap();
        git(&primary, &["init", "-qb", "main"]);
        git(
            &primary,
            &[
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "commit",
                "--allow-empty",
                "-qm",
                "synthetic base",
            ],
        );
        git(
            &primary,
            &[
                "worktree",
                "add",
                "-qb",
                "topic",
                linked.to_str().unwrap(),
                "HEAD",
            ],
        );
        let git_dir = GitRepository::discover(&linked)
            .unwrap()
            .topology()
            .unwrap()
            .git_dir;
        let reservation = LocalCandidateReservation {
            plan_digest: "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            file_identity: file_object,
        };
        let head_lock = git_dir.join("HEAD.lock");

        let index_lock = git_dir.join("index.lock");
        let worktree_lock = git_dir.join("locked");
        let moved = temp.path().join("moved");
        git(
            &primary,
            &[
                "worktree",
                "lock",
                "--reason",
                "independent move guard",
                linked.to_str().unwrap(),
            ],
        );
        assert!(CandidateGitLocks::acquire(&git_dir, reservation).is_err());
        assert_eq!(
            fs::read_to_string(&worktree_lock).unwrap().trim(),
            "independent move guard"
        );
        git(&primary, &["worktree", "unlock", linked.to_str().unwrap()]);
        let owned = git_dir.join("cockpit-local-candidate.owner");
        fs::write(&head_lock, b"independent lock").unwrap();
        assert!(CandidateGitLocks::acquire(&git_dir, reservation).is_err());
        assert_eq!(fs::read(&head_lock).unwrap(), b"independent lock");
        fs::remove_file(&head_lock).unwrap();
        let hold = CandidateGitLocks::acquire(&git_dir, reservation).unwrap();
        assert!(CandidateGitLocks::acquire(&git_dir, reservation).is_err());
        fs::write(linked.join("new.txt"), "disposable test fixture").unwrap();
        for args in [
            &["symbolic-ref", "HEAD", "refs/heads/main"][..],
            &["add", "--", "new.txt"][..],
        ] {
            let output = Command::new("git")
                .args(args)
                .current_dir(&linked)
                .output()
                .unwrap();
            assert!(!output.status.success(), "{output:?}");
        }
        let output = Command::new("git")
            .args([
                "worktree",
                "move",
                linked.to_str().unwrap(),
                moved.to_str().unwrap(),
            ])
            .current_dir(&primary)
            .output()
            .unwrap();
        assert!(!output.status.success(), "{output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("locked"),
            "{output:?}"
        );
        assert!(linked.is_dir() && !moved.exists());
        drop(hold);
        assert!(!head_lock.exists() && !index_lock.exists() && !worktree_lock.exists());
        fs::hard_link(&owned, &worktree_lock).unwrap();
        fs::write(&index_lock, b"separate index owner").unwrap();
        assert!(CandidateGitLocks::acquire(&git_dir, reservation).is_err());
        assert_eq!(fs::read(&worktree_lock).unwrap(), fs::read(&owned).unwrap());
        assert_eq!(fs::read(&index_lock).unwrap(), b"separate index owner");
        fs::remove_file(&worktree_lock).unwrap();
        fs::remove_file(&index_lock).unwrap();
        fs::hard_link(&owned, &head_lock).unwrap();
        fs::hard_link(&owned, &index_lock).unwrap();
        fs::hard_link(&owned, &worktree_lock).unwrap();
        let recovered = CandidateGitLocks::acquire(&git_dir, reservation).unwrap();
        drop(recovered);
        assert!(!head_lock.exists() && !index_lock.exists() && !worktree_lock.exists());
        git(
            &primary,
            &[
                "worktree",
                "move",
                linked.to_str().unwrap(),
                moved.to_str().unwrap(),
            ],
        );
        assert!(!linked.exists() && moved.is_dir());
    }
}
