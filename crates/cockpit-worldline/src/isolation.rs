use crate::WorldlineError;
use std::{
    os::unix::fs::FileTypeExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

/// A host-selected local image and Unix socket for synthetic, offline candidates.
/// This runner does not itself confer WI authority or effect permission.
pub struct DockerIsolation {
    pub image_id: String,
    pub socket: PathBuf,
}

impl DockerIsolation {
    pub(crate) fn run(&self, candidate: &Path, argv: &[&str]) -> Result<(), WorldlineError> {
        if !self.image_id.starts_with("sha256:")
            || self.image_id.len() != 71
            || !self.image_id[7..]
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
            || argv.is_empty()
            || argv.iter().any(|value| value.is_empty())
        {
            return Err(WorldlineError::InvalidPlan(
                "a pinned image ID and a nonempty candidate command are required",
            ));
        }
        let metadata = self.socket.symlink_metadata()?;
        if !metadata.file_type().is_socket() {
            return Err(WorldlineError::InvalidPlan(
                "Docker host must be a direct local Unix socket",
            ));
        }
        let socket = self.socket.canonicalize()?;
        let candidate = candidate.canonicalize()?;
        let candidate_name = candidate.to_str().ok_or(WorldlineError::InvalidPlan(
            "candidate path must be UTF-8 for the local Docker mount",
        ))?;
        if candidate_name.contains([',', ':', '\n', '\r']) {
            return Err(WorldlineError::InvalidPlan(
                "candidate path cannot be represented as a Docker bind mount",
            ));
        }
        let host = format!("unix://{}", socket.display());
        let inspect = Command::new("docker")
            .env_remove("DOCKER_HOST")
            .env_remove("DOCKER_CONFIG")
            .args([
                "--host",
                &host,
                "image",
                "inspect",
                "--format",
                "{{.Id}} {{.Os}}/{{.Architecture}}",
                &self.image_id,
            ])
            .output()?;
        if !inspect.status.success()
            || String::from_utf8_lossy(&inspect.stdout).trim()
                != format!("{} linux/amd64", self.image_id)
        {
            return Err(WorldlineError::IsolationUnavailable(
                "the pinned Linux amd64 image is not already local".into(),
            ));
        }
        let mount = format!("type=bind,source={candidate_name},target=/candidate");
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| WorldlineError::IsolationUnavailable("host clock unavailable".into()))?
            .as_nanos();
        let name = format!("worldline-offline-{}-{nonce}", std::process::id());
        let mut child = Command::new("docker")
            .env_remove("DOCKER_HOST")
            .env_remove("DOCKER_CONFIG")
            .args([
                "--host",
                &host,
                "run",
                "--rm",
                "--name",
                &name,
                "--pull",
                "never",
                "--platform",
                "linux/amd64",
                "--network",
                "none",
                "--read-only",
                "--cap-drop",
                "ALL",
                "--security-opt",
                "no-new-privileges",
                "--pids-limit",
                "64",
                "--memory",
                "256m",
                "--cpus",
                "1",
                "--mount",
                &mount,
                "--workdir",
                "/candidate",
                &self.image_id,
            ])
            .args(argv)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        let deadline = Instant::now() + Duration::from_secs(30);
        let status = loop {
            if let Some(status) = child.try_wait()? {
                break status;
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                let removed = Command::new("docker")
                    .env_remove("DOCKER_HOST")
                    .env_remove("DOCKER_CONFIG")
                    .args(["--host", &host, "rm", "--force", &name])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()?;
                return Err(WorldlineError::IsolationUnavailable(if removed.success() {
                    "candidate timed out and its exact container was stopped".into()
                } else {
                    "candidate timed out; exact container cleanup is unconfirmed".into()
                }));
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        if !status.success() {
            return Err(WorldlineError::IsolationUnavailable(
                "container exited without a candidate".into(),
            ));
        }
        Ok(())
    }
}
