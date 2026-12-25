use super::{
    BoundedGitOutput, CanonicalSshTarget, GitRepository, bounded_process_output_with_timeout,
    observation_command, valid_commit_oid, with_read_only_observation,
};
mod rule;
use rule::{exact_branch_reply, unavailable_branch_reply};

use crate::configured_ssh_target::impose_configured_ssh_command;
use crate::local_transport::ObservationTransport;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

pub(super) const OBSERVATION_BYTES: usize = 16 * 1024;
pub(super) const OBSERVATION_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RemoteBranchObservation {
    Present { oid: String },
    NotAdvertised,
    Unknown(RemoteBranchUnknown),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RemoteBranchUnknown {
    InvalidBranch,
    RemoteBindingChanged,
    Transport,
    InvalidResponse,
}

impl GitRepository {
    pub fn observe_bound_remote_branch(
        &self,
        remote: &str,
        bound_fetch_url: &str,
        full_ref: &str,
    ) -> RemoteBranchObservation {
        self.observe_bound_remote_branch_with_timeout(
            remote,
            bound_fetch_url,
            full_ref,
            OBSERVATION_TIMEOUT,
        )
    }

    pub fn observe_bound_remote_branch_with_timeout(
        &self,
        remote: &str,
        bound_fetch_url: &str,
        full_ref: &str,
        timeout: Duration,
    ) -> RemoteBranchObservation {
        self.observe_bound_remote_branch_using(remote, bound_fetch_url, full_ref, timeout, None)
    }

    pub(crate) fn observe_bound_remote_branch_using(
        &self,
        remote: &str,
        bound_fetch_url: &str,
        full_ref: &str,
        timeout: Duration,
        ssh: Option<&CanonicalSshTarget<'_>>,
    ) -> RemoteBranchObservation {
        use RemoteBranchUnknown::*;

        if !full_ref.starts_with("refs/heads/")
            || !with_read_only_observation(|| {
                self.output_bounded(["check-ref-format", full_ref], OBSERVATION_BYTES)
                    .is_ok_and(|output| output.success)
            })
        {
            return RemoteBranchObservation::Unknown(InvalidBranch);
        }
        let binding_matches = || match ssh {
            Some(target) => {
                target.literal() == bound_fetch_url
                    && self.configured_ssh_target_matches(remote, target)
            }
            None => self.unique_fetch_remote_url(remote).as_deref() == Some(bound_fetch_url),
        };
        if !binding_matches() {
            return RemoteBranchObservation::Unknown(RemoteBindingChanged);
        }
        let Some(transport) =
            ObservationTransport::from_bound_target(bound_fetch_url, ssh.is_some())
        else {
            return RemoteBranchObservation::Unknown(Transport);
        };
        let output = with_read_only_observation(|| {
            let mut command = remote_observation_command(self.root());
            if ssh.is_some() {
                impose_configured_ssh_command(&mut command);
            }
            transport.constrain_local(&mut command);
            command.arg(null_git_directory()).args([
                "ls-remote",
                "--exit-code",
                "--refs",
                "--heads",
                "--upload-pack=git-upload-pack",
                "--",
                transport.operand(),
                full_ref,
            ]);
            bounded_process_output_with_timeout(
                command,
                OBSERVATION_BYTES,
                timeout.min(OBSERVATION_TIMEOUT),
            )
        });
        if !binding_matches() {
            return RemoteBranchObservation::Unknown(RemoteBindingChanged);
        }
        match output {
            Ok(value) => interpret_remote_branch(full_ref, &value),
            Err(_) => RemoteBranchObservation::Unknown(Transport),
        }
    }
}

fn null_git_directory() -> &'static str {
    if cfg!(windows) {
        "--git-dir=NUL"
    } else {
        "--git-dir=/dev/null"
    }
}

pub(super) fn remote_observation_command(directory: &Path) -> Command {
    let mut command = observation_command();
    command
        .arg("-C")
        .arg(directory)
        .args(["-c", "http.followRedirects=false"])
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        .env_remove("GIT_CONFIG")
        .env_remove("GIT_CONFIG_COUNT")
        .env_remove("GIT_CONFIG_PARAMETERS")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_COMMON_DIR")
        .env_remove("GIT_OBJECT_DIRECTORY")
        .env_remove("GIT_ALTERNATE_OBJECT_DIRECTORIES")
        .env("GIT_SSH_COMMAND", "ssh -oBatchMode=yes")
        .env("GIT_ALLOW_PROTOCOL", "file:https:ssh")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    command
}

fn interpret_remote_branch(full_ref: &str, output: &BoundedGitOutput) -> RemoteBranchObservation {
    use RemoteBranchObservation::*;
    use RemoteBranchUnknown::*;
    if unavailable_branch_reply!(
        output.exit_code,
        output.stdout.as_slice(),
        output.stderr.as_slice(),
        |bytes: &[u8]| bytes.is_empty()
    ) {
        return NotAdvertised;
    }
    match output.exit_code {
        Some(0) => {
            let Some((oid, reference)) = std::str::from_utf8(&output.stdout)
                .ok()
                .and_then(|text| text.strip_suffix('\n'))
                .and_then(|text| text.split_once('\t'))
            else {
                return Unknown(InvalidResponse);
            };
            if !exact_branch_reply!(
                full_ref,
                reference,
                oid,
                |left: &str, right: &str| left == right,
                valid_commit_oid
            ) {
                return Unknown(InvalidResponse);
            }
            Present { oid: oid.into() }
        }
        Some(2) => Unknown(InvalidResponse),
        _ => Unknown(Transport),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_reply_requires_exact_ref_and_hex_oid_width() {
        use RemoteBranchObservation::*;
        use RemoteBranchUnknown::*;
        let full_ref = "refs/heads/topic";
        for size in [39usize, 40, 41, 63, 64, 65] {
            for repeated in ['0', 'A', 'f', 'z'] {
                let oid = repeated.to_string().repeat(size);
                let stdout = format!("{oid}\t{full_ref}\n").into_bytes();
                let output = BoundedGitOutput {
                    success: true,
                    stdout,
                    stderr: Vec::new(),
                    exit_code: Some(0),
                };
                let expected = if matches!(size, 40 | 64) && repeated.is_ascii_hexdigit() {
                    Present { oid }
                } else {
                    Unknown(InvalidResponse)
                };
                assert_eq!(interpret_remote_branch(full_ref, &output), expected);
            }
        }
        let oid = "a".repeat(40);
        for stdout in [
            format!("{oid}\trefs/heads/topic-other\n").into_bytes(),
            format!("{oid}\t{full_ref}").into_bytes(),
            format!("{oid}\t{full_ref}\n{oid}\t{full_ref}\n").into_bytes(),
            format!("{oid} {full_ref}\n").into_bytes(),
            vec![255, 10],
        ] {
            assert_eq!(
                interpret_remote_branch(
                    full_ref,
                    &BoundedGitOutput {
                        success: true,
                        stdout,
                        stderr: Vec::new(),
                        exit_code: Some(0),
                    }
                ),
                Unknown(InvalidResponse)
            );
        }
    }

    #[test]
    fn only_silent_status_two_is_not_advertised() {
        use RemoteBranchObservation::*;
        use RemoteBranchUnknown::*;
        for code in [
            None,
            Some(i32::MIN),
            Some(-1),
            Some(0),
            Some(1),
            Some(2),
            Some(129),
        ] {
            for stdout in [b"".as_slice(), b"unexpected".as_slice()] {
                for stderr in [b"".as_slice(), b"diagnostic".as_slice()] {
                    let output = BoundedGitOutput {
                        success: code == Some(0),
                        stdout: stdout.into(),
                        stderr: stderr.into(),
                        exit_code: code,
                    };
                    let expected = match code {
                        Some(2) if stdout.is_empty() && stderr.is_empty() => NotAdvertised,
                        Some(0 | 2) => Unknown(InvalidResponse),
                        _ => Unknown(Transport),
                    };
                    assert_eq!(
                        interpret_remote_branch("refs/heads/topic", &output),
                        expected
                    );
                }
            }
        }
    }
}
