use super::remote_ref_observation::{
    OBSERVATION_BYTES, OBSERVATION_TIMEOUT, remote_observation_command,
};
use super::{
    CanonicalSshTarget, GitError, GitRepository, OBSERVATION_DEADLINE, RemoteBranchObservation,
    RemoteBranchUnknown, bounded_process_output_with_timeout, valid_commit_oid,
    validate_literal_repo_path, with_read_only_observation,
};
use crate::configured_ssh_target::impose_configured_ssh_command;
use crate::local_transport::ObservationTransport;
use std::path::Path;
use std::time::Instant;

mod rule;
use rule::remote_rule_tip_is_current;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RemoteBranchFile {
    Present {
        tip: String,
        bytes: Vec<u8>,
    },
    MissingBranch,
    MissingFile {
        tip: String,
    },
    InvalidFile {
        tip: String,
        reason: RemoteBranchFileInvalid,
    },
    Unavailable(RemoteBranchFileUnavailable),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RemoteBranchFileInvalid {
    NotRegular,
    TooLarge,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RemoteBranchFileUnavailable {
    InvalidPath,
    Branch(RemoteBranchUnknown),
    PrivateObjectStore,
    Transfer,
    TipChanged,
    ObjectRead,
    Deadline,
}

impl GitRepository {
    pub fn read_bound_remote_branch_file(
        &self,
        remote: &str,
        bound_fetch_url: &str,
        full_ref: &str,
        path: &str,
        max_bytes: usize,
    ) -> RemoteBranchFile {
        self.read_bound_remote_branch_file_using(
            remote,
            bound_fetch_url,
            full_ref,
            path,
            max_bytes,
            None,
        )
    }

    pub fn read_bound_configured_ssh_branch_file(
        &self,
        remote: &str,
        target: &CanonicalSshTarget<'_>,
        full_ref: &str,
        path: &str,
        max_bytes: usize,
    ) -> RemoteBranchFile {
        self.read_bound_remote_branch_file_using(
            remote,
            target.literal(),
            full_ref,
            path,
            max_bytes,
            Some(target),
        )
    }

    fn read_bound_remote_branch_file_using(
        &self,
        remote: &str,
        bound_fetch_url: &str,
        full_ref: &str,
        path: &str,
        max_bytes: usize,
        ssh: Option<&CanonicalSshTarget<'_>>,
    ) -> RemoteBranchFile {
        use RemoteBranchFile::*;
        use RemoteBranchFileUnavailable::*;
        if validate_literal_repo_path(path).is_err() {
            return Unavailable(InvalidPath);
        }
        let local = Instant::now() + OBSERVATION_TIMEOUT;
        let deadline = OBSERVATION_DEADLINE
            .get()
            .map_or(local, |outer| outer.min(local));
        let observe = || {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(Deadline);
            }
            match self.observe_bound_remote_branch_using(
                remote,
                bound_fetch_url,
                full_ref,
                remaining,
                ssh,
            ) {
                RemoteBranchObservation::Present { oid } => Ok(Some(oid)),
                RemoteBranchObservation::NotAdvertised => Ok(None),
                RemoteBranchObservation::Unknown(reason) => Err(Branch(reason)),
            }
        };
        let tip = match observe() {
            Ok(Some(tip)) => tip,
            Ok(None) => return MissingBranch,
            Err(reason) => return Unavailable(reason),
        };
        let Some(transport) =
            ObservationTransport::from_bound_target(bound_fetch_url, ssh.is_some())
        else {
            return Unavailable(Transfer);
        };
        let read = || -> Result<(String, RemoteBranchFile), RemoteBranchFileUnavailable> {
            let scratch = tempfile::Builder::new()
                .prefix("cockpit-remote-rule-")
                .tempdir()
                .map_err(|_| PrivateObjectStore)?;
            let object_format = if tip.len() == 64 {
                "--object-format=sha256"
            } else {
                "--object-format=sha1"
            };
            scratch_command(
                scratch.path(),
                ["init", "--bare", "--template=", object_format],
                deadline,
                OBSERVATION_BYTES,
                None,
            )
            .map_err(|_| PrivateObjectStore)?;
            #[cfg(windows)]
            let scratch_identity = scratch
                .path()
                .canonicalize()
                .map_err(|_| PrivateObjectStore)?;
            #[cfg(windows)]
            let scratch_operand =
                crate::local_transport::canonical_windows_git_operand(&scratch_identity)
                    .ok_or(PrivateObjectStore)?;
            #[cfg(windows)]
            let scratch_git = scratch_operand.as_ref();
            #[cfg(not(windows))]
            let scratch_git = scratch.path().to_str().ok_or(PrivateObjectStore)?;
            scratch_command(
                self.root(),
                [
                    "--git-dir",
                    scratch_git,
                    "fetch",
                    "--quiet",
                    "--no-auto-maintenance",
                    "--no-tags",
                    "--no-recurse-submodules",
                    "--depth=1",
                    "--upload-pack=git-upload-pack",
                    "--",
                    transport.operand(),
                    full_ref,
                ],
                deadline,
                OBSERVATION_BYTES,
                Some((&transport, ssh.is_some())),
            )
            .map_err(|_| Transfer)?;
            let fetched = scratch_command(
                scratch.path(),
                [
                    "--no-replace-objects",
                    "rev-parse",
                    "--verify",
                    "FETCH_HEAD^{commit}",
                ],
                deadline,
                OBSERVATION_BYTES,
                None,
            )
            .map_err(|_| ObjectRead)?;
            let fetched = std::str::from_utf8(fetched.trim_ascii_end()).map_err(|_| ObjectRead)?;
            if fetched != tip {
                return Err(TipChanged);
            }
            let entry = scratch_command(
                scratch.path(),
                [
                    "--no-replace-objects",
                    "--literal-pathspecs",
                    "ls-tree",
                    "-z",
                    &tip,
                    "--",
                    path,
                ],
                deadline,
                OBSERVATION_BYTES,
                None,
            )
            .map_err(|_| ObjectRead)?;
            let file = if entry.is_empty() {
                MissingFile { tip: tip.clone() }
            } else {
                let (mode, blob) = parse_tree_entry(&entry, path).ok_or(ObjectRead)?;
                match (mode, blob) {
                    ("100644" | "100755", Some(blob)) => match scratch_command(
                        scratch.path(),
                        ["--no-replace-objects", "cat-file", "blob", blob],
                        deadline,
                        max_bytes,
                        None,
                    ) {
                        Ok(bytes) => Present {
                            tip: tip.clone(),
                            bytes,
                        },
                        Err(GitError::OutputLimitExceeded { .. }) => InvalidFile {
                            tip: tip.clone(),
                            reason: RemoteBranchFileInvalid::TooLarge,
                        },
                        Err(_) => return Err(ObjectRead),
                    },
                    _ => InvalidFile {
                        tip: tip.clone(),
                        reason: RemoteBranchFileInvalid::NotRegular,
                    },
                }
            };
            Ok((fetched.to_owned(), file))
        };
        let (fetched, result) = match read() {
            Ok(result) => result,
            Err(reason) => return Unavailable(reason),
        };
        match observe() {
            Ok(Some(latest))
                if remote_rule_tip_is_current!(
                    tip.as_str(),
                    fetched.as_str(),
                    latest.as_str(),
                    |left: &str, right: &str| left == right
                ) =>
            {
                result
            }
            Ok(_) => Unavailable(TipChanged),
            Err(reason) => Unavailable(reason),
        }
    }
}

fn scratch_command<const N: usize>(
    directory: &Path,
    args: [&str; N],
    deadline: Instant,
    max_bytes: usize,
    transport: Option<(&ObservationTransport<'_>, bool)>,
) -> Result<Vec<u8>, GitError> {
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return Err(GitError::CommandTimeout { timeout_ms: 0 });
    }
    with_read_only_observation(|| {
        let mut command = remote_observation_command(directory);
        if let Some((transport, ssh)) = transport {
            if ssh {
                impose_configured_ssh_command(&mut command);
            }
            transport.constrain_local(&mut command);
        }
        command.args(args);
        let output = bounded_process_output_with_timeout(command, max_bytes, remaining)?;
        if output.success {
            Ok(output.stdout)
        } else {
            Err(GitError::Command(
                "private remote observation failed".into(),
            ))
        }
    })
}

fn parse_tree_entry<'a>(entry: &'a [u8], path: &str) -> Option<(&'a str, Option<&'a str>)> {
    let entry = std::str::from_utf8(entry).ok()?.strip_suffix('\0')?;
    let (header, observed_path) = entry.split_once('\t')?;
    if observed_path != path {
        return None;
    }
    let mut fields = header.split(' ');
    let (mode, kind, object) = (fields.next()?, fields.next()?, fields.next()?);
    if fields.next().is_some() || !valid_commit_oid(object) {
        return None;
    }
    Some((mode, (kind == "blob").then_some(object)))
}
