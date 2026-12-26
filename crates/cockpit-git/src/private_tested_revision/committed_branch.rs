//! One leased, fast-forward publication of an existing commit to one branch.
//!
//! The send runs in a private repository that only borrows the source object
//! store, so the source repository's configuration and hooks never take part.

use super::{local_send::private_send_config, private_git, private_git_command};
use crate::{
    CanonicalSshTarget, GitError, GitRepository, READ_ONLY_OBSERVATION, RemoteBranchObservation,
    bounded_process_output_with_timeout,
    configured_ssh_target::impose_configured_ssh_command,
    local_transport::{LocalGitTransport, ObservationTransport},
    valid_commit_oid, with_observation_deadline,
};
use std::{
    fs,
    time::{Duration, Instant},
};

const PUBLISH_BUDGET: Duration = Duration::from_secs(60);
const PUBLISH_OUTPUT_LIMIT: usize = 16 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BranchPublishRefusal {
    InvalidRequest,
    TargetChanged,
    RemoteUnobservable,
    NotFastForward,
    PrivateTransportUnavailable,
    AuthorityChanged,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BranchPublish {
    /// Nothing was sent.
    Refused(BranchPublishRefusal),
    /// The remote branch already holds the commit; nothing was sent.
    AlreadyAtCommit,
    /// The send ran once and the remote branch reads back as the commit.
    Confirmed,
    /// The send ran but its result is not established. Read back; do not resend.
    Unconfirmed,
}

impl GitRepository {
    pub fn publish_committed_branch_once(
        &self,
        remote: &str,
        configured_target: &str,
        full_ref: &str,
        commit: &str,
        authority_is_current: impl FnOnce() -> bool,
    ) -> BranchPublish {
        use BranchPublish::{AlreadyAtCommit, Confirmed, Refused, Unconfirmed};
        use BranchPublishRefusal as Why;
        if READ_ONLY_OBSERVATION.get()
            || !valid_commit_oid(commit)
            || !full_ref.starts_with("refs/heads/")
        {
            return Refused(Why::InvalidRequest);
        }
        let ssh = CanonicalSshTarget::parse(configured_target);
        let local = match &ssh {
            Some(_) => None,
            None => match LocalGitTransport::from_exact_target(configured_target) {
                Some(local) => Some(local),
                None => return Refused(Why::InvalidRequest),
            },
        };
        let operand = local
            .as_ref()
            .map_or(configured_target, LocalGitTransport::operand);
        let deadline = Instant::now() + PUBLISH_BUDGET;
        let remaining = || deadline.saturating_duration_since(Instant::now());
        let configured_matches = || {
            with_observation_deadline(deadline, || match &ssh {
                Some(target) => self.configured_ssh_target_matches(remote, target),
                None => {
                    self.unique_fetch_remote_url(remote).as_deref() == Some(configured_target)
                        && self.unique_push_remote_url(remote).as_deref() == Some(configured_target)
                }
            })
        };
        let observe = || {
            self.observe_bound_remote_branch_using(
                remote,
                configured_target,
                full_ref,
                remaining(),
                ssh.as_ref(),
            )
        };
        if !configured_matches() {
            return Refused(Why::TargetChanged);
        }
        let tip = match observe() {
            RemoteBranchObservation::Present { oid } if oid == commit => return AlreadyAtCommit,
            RemoteBranchObservation::Present { oid } => Some(oid),
            RemoteBranchObservation::NotAdvertised => None,
            RemoteBranchObservation::Unknown(_) => return Refused(Why::RemoteUnobservable),
        };
        if let Some(tip) = &tip {
            // A remote tip that is unknown locally is not a proven ancestor.
            let ancestor = with_observation_deadline(deadline, || {
                self.is_ancestor_bounded(tip, commit, PUBLISH_OUTPUT_LIMIT)
            });
            if !matches!(ancestor, Ok(true)) {
                return Refused(Why::NotFastForward);
            }
        }
        let objects = with_observation_deadline(deadline, || {
            self.output_bounded(
                [
                    "rev-parse",
                    "--path-format=absolute",
                    "--git-path",
                    "objects",
                ],
                PUBLISH_OUTPUT_LIMIT,
            )
        });
        let Some(objects) = objects
            .ok()
            .filter(|output| output.success)
            .and_then(|output| {
                let path = std::str::from_utf8(&output.stdout).ok()?;
                let path = path.trim_end_matches(['\r', '\n']);
                (!path.is_empty() && !path.contains(['\r', '\n'])).then(|| path.to_owned())
            })
        else {
            return Refused(Why::PrivateTransportUnavailable);
        };
        let format = if commit.len() == 64 {
            "--object-format=sha256"
        } else {
            "--object-format=sha1"
        };
        let Ok(private) = tempfile::tempdir() else {
            return Refused(Why::PrivateTransportUnavailable);
        };
        let root = private.path();
        let prepared = private_git(root, &["init", "-q", "--template=", format]).is_ok()
            && fs::create_dir_all(root.join(".git/objects/info")).is_ok()
            && fs::write(
                root.join(".git/objects/info/alternates"),
                format!("{objects}\n"),
            )
            .is_ok();
        if !prepared {
            return Refused(Why::PrivateTransportUnavailable);
        }
        let lease = format!(
            "--force-with-lease={full_ref}:{}",
            tip.as_deref().unwrap_or_default()
        );
        let refspec = format!("{commit}:{full_ref}");
        let mut send = private_git_command(
            root,
            &[
                "push",
                "--porcelain",
                "--no-follow-tags",
                "--recurse-submodules=no",
                &lease,
                "--",
                operand,
                &refspec,
            ],
        );
        if ssh.is_some() {
            impose_configured_ssh_command(&mut send);
        } else {
            ObservationTransport::Local(operand.into()).constrain_local(&mut send);
        }
        // Last checks before the only send.
        if !with_observation_deadline(deadline, authority_is_current) {
            return Refused(Why::AuthorityChanged);
        }
        if !private_send_config(root, remaining()) {
            return Refused(Why::PrivateTransportUnavailable);
        }
        if !configured_matches() || remaining().is_zero() {
            return Refused(Why::TargetChanged);
        }
        let sent = bounded_process_output_with_timeout(send, PUBLISH_OUTPUT_LIMIT, remaining());
        let read_back = matches!(
            observe(),
            RemoteBranchObservation::Present { oid } if oid == commit
        );
        if sent.is_ok_and(|result| result.success) && read_back {
            Confirmed
        } else {
            Unconfirmed
        }
    }
}

impl GitRepository {
    /// The full ref HEAD points at, or `None` when detached.
    pub fn current_branch_ref_bounded(&self) -> Result<Option<String>, GitError> {
        let output = self.output_bounded(["symbolic-ref", "--quiet", "HEAD"], 4 * 1024)?;
        if !output.success {
            return Ok(None);
        }
        let name = std::str::from_utf8(&output.stdout)
            .map_err(|_| GitError::InvalidUtf8)?
            .trim_end_matches(['\r', '\n']);
        Ok(name.starts_with("refs/heads/").then(|| name.to_owned()))
    }

    /// Whether any commit reachable from `commit` changed `path`. A shallow
    /// history that shows no such commit proves nothing and is an error.
    pub fn path_in_history_bounded(
        &self,
        commit: &str,
        path: &str,
        max_output_bytes: usize,
    ) -> Result<bool, GitError> {
        if !valid_commit_oid(commit) {
            return Err(GitError::InvalidRevision(commit.into()));
        }
        let history = self.output_bounded(
            [
                "--no-replace-objects",
                "log",
                "--full-history",
                "--max-count=1",
                "--format=%H",
                commit,
                "--",
                path,
            ],
            max_output_bytes,
        )?;
        let shallow =
            self.output_bounded(["rev-parse", "--is-shallow-repository"], max_output_bytes)?;
        let found = !history.stdout.is_empty();
        if !history.success || !shallow.success || (!found && shallow.stdout != b"false\n") {
            return Err(GitError::InvalidRevision(commit.into()));
        }
        Ok(found)
    }

    /// The content `path` had the last time a commit reachable from `commit`
    /// added or changed it.
    pub fn last_file_version_bounded(
        &self,
        commit: &str,
        path: &str,
        max_output_bytes: usize,
    ) -> Result<Option<Vec<u8>>, GitError> {
        if !self.path_in_history_bounded(commit, path, max_output_bytes)? {
            return Ok(None);
        }
        let found = self.output_bounded(
            [
                "--no-replace-objects",
                "log",
                "--full-history",
                "--diff-filter=AMT",
                "--max-count=1",
                "--format=%H",
                commit,
                "--",
                path,
            ],
            max_output_bytes,
        )?;
        let changed = String::from_utf8_lossy(&found.stdout).trim().to_owned();
        if !found.success || !valid_commit_oid(&changed) {
            return Err(GitError::InvalidRevision(commit.into()));
        }
        let object = format!("{changed}:{path}");
        let content = self.output_bounded(
            ["--no-replace-objects", "cat-file", "blob", object.as_str()],
            max_output_bytes,
        )?;
        if !content.success {
            return Err(GitError::InvalidRevision(object));
        }
        Ok(Some(content.stdout))
    }

    /// Every path that differs between two commits, deletions included.
    pub fn all_changed_paths_bounded(
        &self,
        previous: &str,
        current: &str,
        max_output_bytes: usize,
    ) -> Result<Vec<String>, GitError> {
        for revision in [previous, current] {
            if !valid_commit_oid(revision) {
                return Err(GitError::InvalidRevision(revision.into()));
            }
        }
        let output = self.output_bounded(
            [
                "--no-replace-objects",
                "diff",
                "--no-ext-diff",
                "--no-textconv",
                "--no-renames",
                "--name-only",
                "-z",
                previous,
                current,
            ],
            max_output_bytes,
        )?;
        if !output.success {
            return Err(GitError::InvalidRevision(current.into()));
        }
        output
            .stdout
            .split(|byte| *byte == 0)
            .filter(|path| !path.is_empty())
            .map(|path| {
                std::str::from_utf8(path)
                    .map(str::to_owned)
                    .map_err(|_| GitError::InvalidUtf8)
            })
            .collect()
    }
}
