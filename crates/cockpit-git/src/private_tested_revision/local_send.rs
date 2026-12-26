use super::{
    ImportedFinalCommit, exact_value, private_git_command,
    selection_rule::{
        exact_optional_identity, final_authority_send_ready, local_ordinary_send_ready,
    },
};
use crate::{
    CanonicalSshTarget, GitRepository, READ_ONLY_OBSERVATION, RemoteBranchObservation,
    bounded_process_output_with_timeout, configured_ssh_target::impose_configured_ssh_command,
    local_transport::LocalGitTransport, with_observation_deadline,
};
use std::{
    fs,
    path::Path,
    time::{Duration, Instant},
};

const SEND_BUDGET: Duration = Duration::from_secs(15);
const SEND_OUTPUT_LIMIT: usize = 16 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LocalOrdinaryGitSend {
    Refused,
    Unconfirmed,
    Confirmed,
}

impl ImportedFinalCommit<'_> {
    pub fn send_bound_local_branch_once(
        self,
        source: &GitRepository,
        remote: &str,
        configured_target: &str,
        full_ref: &str,
    ) -> LocalOrdinaryGitSend {
        self.send_bound_local_branch_once_if_current(
            source,
            remote,
            configured_target,
            full_ref,
            || true,
        )
    }

    pub fn send_bound_local_branch_once_if_current(
        self,
        source: &GitRepository,
        remote: &str,
        configured_target: &str,
        full_ref: &str,
        scope_is_current: impl FnOnce() -> bool,
    ) -> LocalOrdinaryGitSend {
        self.send_bound_branch_once(
            source,
            remote,
            configured_target,
            full_ref,
            None,
            scope_is_current,
        )
    }

    pub fn send_bound_configured_ssh_branch_once(
        self,
        source: &GitRepository,
        remote: &str,
        target: &CanonicalSshTarget<'_>,
        full_ref: &str,
    ) -> LocalOrdinaryGitSend {
        self.send_bound_configured_ssh_branch_once_if_current(
            source,
            remote,
            target,
            full_ref,
            || true,
        )
    }

    pub fn send_bound_configured_ssh_branch_once_if_current(
        self,
        source: &GitRepository,
        remote: &str,
        target: &CanonicalSshTarget<'_>,
        full_ref: &str,
        scope_is_current: impl FnOnce() -> bool,
    ) -> LocalOrdinaryGitSend {
        self.send_bound_branch_once(
            source,
            remote,
            target.literal(),
            full_ref,
            Some(target),
            scope_is_current,
        )
    }

    fn send_bound_branch_once(
        self,
        source: &GitRepository,
        remote: &str,
        configured_target: &str,
        full_ref: &str,
        ssh: Option<&CanonicalSshTarget<'_>>,
        scope_is_current: impl FnOnce() -> bool,
    ) -> LocalOrdinaryGitSend {
        use LocalOrdinaryGitSend::{Confirmed, Refused, Unconfirmed};
        if READ_ONLY_OBSERVATION.get() {
            return Refused;
        }
        let local_transport;
        let transport_operand = if ssh.is_some() {
            configured_target
        } else {
            let Some(local) = LocalGitTransport::from_exact_target(configured_target) else {
                return Refused;
            };
            local_transport = local;
            local_transport.operand()
        };
        let deadline = Instant::now() + SEND_BUDGET;
        let remaining = || deadline.saturating_duration_since(Instant::now());
        let configured_matches = || {
            with_observation_deadline(deadline, || match ssh {
                Some(target) => source.configured_ssh_target_matches(remote, target),
                None => {
                    exact_optional_identity!(
                        source.unique_fetch_remote_url(remote).as_deref(),
                        configured_target,
                        exact_value
                    ) && exact_optional_identity!(
                        source.unique_push_remote_url(remote).as_deref(),
                        configured_target,
                        exact_value
                    )
                }
            })
        };
        let observe = || {
            if !configured_matches() {
                return None;
            }
            match source.observe_bound_remote_branch_using(
                remote,
                configured_target,
                full_ref,
                remaining(),
                ssh,
            ) {
                RemoteBranchObservation::Present { oid } => Some(oid),
                _ => None,
            }
        };
        let transport_verified = || {
            if ssh.is_some() {
                return configured_matches();
            }
            if !LocalGitTransport::from_exact_target(configured_target)
                .is_some_and(|current| current.operand() == transport_operand)
            {
                return false;
            }
            let bare = bounded_process_output_with_timeout(
                private_git_command(
                    self.checkout().root(),
                    &[
                        "--git-dir",
                        transport_operand,
                        "rev-parse",
                        "--is-bare-repository",
                    ],
                ),
                64,
                remaining(),
            );
            bare.is_ok_and(|result| result.success && result.stdout.trim_ascii_end() == b"true")
        };
        if !local_ordinary_send_ready!(
            typed,
            transport_verified(),
            self.checkout()
                .observes_final_source(source, self.revision(), deadline),
            observe().as_deref(),
            self.checkout().original_parent_oid(),
            private_send_config(self.checkout().root(), remaining()),
            configured_matches(),
            Instant::now(),
            deadline,
            exact_value
        ) {
            return Refused;
        }
        let refspec = format!("{}:{full_ref}", self.revision());
        let exact_parent_lease = format!(
            "--force-with-lease={full_ref}:{}",
            self.checkout().original_parent_oid()
        );
        let mut send = private_git_command(
            self.checkout().root(),
            &[
                "push",
                "--porcelain",
                "--no-follow-tags",
                "--recurse-submodules=no",
                &exact_parent_lease,
                "--",
                transport_operand,
                &refspec,
            ],
        );
        if ssh.is_some() {
            impose_configured_ssh_command(&mut send);
        } else {
            send.env("GIT_ALLOW_PROTOCOL", "file");
        }
        if !final_authority_send_ready!(
            with_observation_deadline(deadline, scope_is_current),
            transport_verified(),
            self.checkout()
                .observes_final_source(source, self.revision(), deadline),
            private_send_config(self.checkout().root(), remaining()),
            configured_matches(),
            Instant::now(),
            deadline
        ) {
            return Refused;
        }
        let output = bounded_process_output_with_timeout(send, SEND_OUTPUT_LIMIT, remaining());
        if output.is_ok_and(|result| result.success)
            && exact_optional_identity!(observe().as_deref(), self.revision(), exact_value)
        {
            Confirmed
        } else {
            Unconfirmed
        }
    }
}

pub(super) fn private_send_config(root: &Path, timeout: Duration) -> bool {
    let git = root.join(".git");
    let owned_directory = fs::symlink_metadata(&git).is_ok_and(|s| s.file_type().is_dir());
    let plain_config =
        fs::symlink_metadata(git.join("config")).is_ok_and(|s| s.file_type().is_file());
    let hooks = git.join("hooks");
    let no_hooks = match fs::symlink_metadata(&hooks) {
        Ok(metadata) if metadata.file_type().is_dir() => {
            fs::read_dir(hooks).is_ok_and(|mut entries| entries.next().is_none())
        }
        Err(error) => error.kind() == std::io::ErrorKind::NotFound,
        _ => false,
    };
    if !owned_directory || !plain_config || !no_hooks || timeout.is_zero() {
        return false;
    }
    bounded_process_output_with_timeout(
        private_git_command(
            root,
            &["config", "--local", "--no-includes", "--null", "--list"],
        ),
        SEND_OUTPUT_LIMIT,
        timeout,
    )
    .is_ok_and(|result| {
        result.success
            && result.stdout.strip_suffix(&[0]).is_some_and(|values| {
                values.split(|byte| *byte == 0).all(|entry| {
                    let Some(separator) = entry.iter().position(|byte| *byte == b'\n') else {
                        return false;
                    };
                    if &entry[..separator] == b"core.symlinks" {
                        return &entry[separator + 1..] == b"false";
                    }
                    matches!(
                        &entry[..separator],
                        b"core.repositoryformatversion"
                            | b"core.filemode"
                            | b"core.bare"
                            | b"core.logallrefupdates"
                            | b"core.ignorecase"
                            | b"core.precomposeunicode"
                            | b"extensions.objectformat"
                    )
                })
            })
    })
}

#[cfg(test)]
mod private_init_config_tests {
    use super::*;

    #[test]
    fn git_generated_no_symlink_capability_must_not_refuse_an_owned_refs_only_transport() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        let git = |args: &[&str]| {
            let result = bounded_process_output_with_timeout(
                private_git_command(root, args),
                4 * 1024,
                Duration::from_secs(10),
            )
            .unwrap();
            assert!(result.success, "{args:?}");
        };
        git(&["init", "-q", "--template="]);
        assert!(private_send_config(root, Duration::from_secs(10)));
        git(&["config", "--local", "core.symlinks", "false"]);
        assert!(
            private_send_config(root, Duration::from_secs(10)),
            "a Git-generated filesystem capability is not an external transport override"
        );
        git(&["config", "--local", "core.symlinks", "true"]);
        assert!(!private_send_config(root, Duration::from_secs(10)));
        git(&["config", "--local", "core.symlinks", "false\ntrue"]);
        assert!(!private_send_config(root, Duration::from_secs(10)));
        git(&["config", "--local", "core.symlinks", "false"]);
        git(&["config", "--local", "core.hooksPath", "unexpected-hooks"]);
        assert!(!private_send_config(root, Duration::from_secs(10)));
    }
}
