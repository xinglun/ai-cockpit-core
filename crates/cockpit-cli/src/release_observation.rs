use cockpit_release::{
    ReleaseError,
    version_consistency::{
        self, VersionConsistencyReport, VersionObservation, VersionObservationOutput,
        WorkspaceVersion,
    },
};
use std::{
    io,
    path::Path,
    process::{Command, Output},
    time::{Duration, Instant},
};

pub struct ReleaseObservation {
    deadline: Instant,
}

impl ReleaseObservation {
    pub fn new() -> Self {
        let deadline = Instant::now()
            + Duration::from_secs(cockpit_protocol::MAX_VERIFICATION_TIMEOUT_SECONDS);
        Self {
            deadline: cockpit_git::inherited_observation_deadline()
                .map_or(deadline, |prior| prior.min(deadline)),
        }
    }

    pub fn within<T>(&self, operation: impl FnOnce() -> T) -> T {
        cockpit_git::with_observation_deadline(self.deadline, operation)
    }

    pub fn output(&self, command: Command) -> io::Result<Output> {
        let program = command.get_program().to_string_lossy().into_owned();
        cockpit_git::bounded_observation_command_output(command, self.deadline, usize::MAX)
            .map_err(|error| observation_error(&program, error))
    }

    pub fn status(&self, command: Command) -> io::Result<std::process::ExitStatus> {
        let program = command.get_program().to_string_lossy().into_owned();
        cockpit_git::bounded_observation_command_status(command, self.deadline)
            .map_err(|error| observation_error(&program, error))
    }
}

fn observation_error(program: &str, error: cockpit_git::GitError) -> io::Error {
    let kind = match error {
        cockpit_git::GitError::CommandTimeout { .. }
        | cockpit_git::GitError::OutputPipeCloseTimeout { .. } => io::ErrorKind::TimedOut,
        _ => io::ErrorKind::Other,
    };
    io::Error::new(kind, format!("{program} observation: {error}"))
}

impl Default for ReleaseObservation {
    fn default() -> Self {
        Self::new()
    }
}

impl VersionObservation for ReleaseObservation {
    fn output(
        &mut self,
        repository: &Path,
        program: &str,
        args: &[&str],
    ) -> io::Result<VersionObservationOutput> {
        let mut command = Command::new(program);
        command.current_dir(repository).args(args);
        let output = ReleaseObservation::output(self, command)?;
        Ok(VersionObservationOutput {
            success: output.status.success(),
            stdout: output.stdout,
            stderr: output.stderr,
        })
    }
}

pub fn validate_workspace_versions(repository: &Path) -> Result<WorkspaceVersion, ReleaseError> {
    version_consistency::validate_workspace_versions(repository, &mut ReleaseObservation::new())
}

pub fn validate_source(repository: &Path) -> Result<VersionConsistencyReport, ReleaseError> {
    version_consistency::validate_source(repository, &mut ReleaseObservation::new())
}

pub fn validate_public_release_assets(
    repository: &Path,
    slug: &str,
    tag: &str,
) -> Result<(), ReleaseError> {
    version_consistency::validate_public_release_assets(
        repository,
        slug,
        tag,
        &mut ReleaseObservation::new(),
    )
}

pub fn validate_source_and_generated_versions(
    repository: &Path,
) -> Result<(String, String), ReleaseError> {
    version_consistency::validate_source_and_generated_versions(
        repository,
        &mut ReleaseObservation::new(),
    )
}

#[cfg(all(test, unix))]
mod status_tests {
    use super::*;
    use std::{fs, process::Stdio};

    #[test]
    fn operation_status_preserves_streaming_and_refuses_late_command() {
        let fixture = tempfile::tempdir().unwrap();
        let output = fixture.path().join("stream");
        let observation = ReleaseObservation::new();
        let mut command = Command::new("/bin/sh");
        command
            .args(["-c", "printf exact-stream"])
            .stdout(fs::File::create(&output).unwrap());
        assert!(observation.status(command).unwrap().success());
        assert_eq!(fs::read(&output).unwrap(), b"exact-stream");
        let start = Instant::now();
        let error =
            cockpit_git::with_observation_deadline(start + Duration::from_millis(100), || {
                let observation = ReleaseObservation::new();
                let mut command = Command::new("/bin/sh");
                command.args(["-c", "/bin/sleep 2"]).stdout(Stdio::null());
                observation.status(command).unwrap_err()
            });
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        assert!(start.elapsed() < Duration::from_millis(1500));
    }
}
