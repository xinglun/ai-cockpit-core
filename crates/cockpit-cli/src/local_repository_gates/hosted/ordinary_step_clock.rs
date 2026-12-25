use anyhow::{Context, Result, ensure};
use rustix::{
    fs::{MemfdFlags, SealFlags, fcntl_add_seals, fcntl_get_seals, memfd_create},
    time::{ClockId, clock_gettime},
};
use serde::{Deserialize, Serialize};
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom, Write},
    os::{fd::AsFd, unix::fs::MetadataExt},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const STEP_NS: u64 =
    cockpit_verification::workflow_structure::ORDINARY_LINUX_GATE_STEP_SECONDS * 1_000_000_000;
const MAX_WIRE: u64 = 4096;
const CLOCK_SEALS: SealFlags = SealFlags::WRITE
    .union(SealFlags::GROW)
    .union(SealFlags::SHRINK)
    .union(SealFlags::SEAL);

pub(crate) struct OriginalStepStart(u64);

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StepClock {
    schema_version: u32,
    entry: String,
    repository: PathBuf,
    runtime_device: u64,
    runtime_inode: u64,
    start_ns: u64,
}

fn monotonic_ns() -> Result<u64> {
    let now = clock_gettime(ClockId::Monotonic);
    u64::try_from(now.tv_sec)?
        .checked_mul(1_000_000_000)
        .and_then(|seconds| seconds.checked_add(u64::try_from(now.tv_nsec).ok()?))
        .context("invalid hosted monotonic clock")
}

impl OriginalStepStart {
    pub(crate) fn observe() -> Result<Self> {
        Ok(Self(monotonic_ns()?))
    }

    pub(crate) fn seal(self, repository: &Path, runtime: &Path) -> Result<File> {
        let runtime = runtime.metadata()?;
        let current = File::open("/proc/self/exe")?.metadata()?;
        ensure!(
            runtime.dev() == current.dev() && runtime.ino() == current.ino(),
            "ordinary clock belongs only to the executing Runtime"
        );
        let clock = StepClock {
            schema_version: 1,
            entry: "ordinary_hosted_gate_step".into(),
            repository: repository.canonicalize()?,
            runtime_device: runtime.dev(),
            runtime_inode: runtime.ino(),
            start_ns: self.0,
        };
        let mut descriptor = File::from(memfd_create(
            c"cockpit-original-ordinary-clock",
            MemfdFlags::ALLOW_SEALING | MemfdFlags::CLOEXEC,
        )?);
        let payload = serde_json::to_vec(&clock)?;
        ensure!(
            payload.len() as u64 <= MAX_WIRE,
            "ordinary clock descriptor exceeds bound"
        );
        descriptor.write_all(&payload)?;
        descriptor.seek(SeekFrom::Start(0))?;
        fcntl_add_seals(&descriptor, CLOCK_SEALS)?;
        Ok(descriptor)
    }
}

pub(super) fn receive(repository: &Path) -> Result<Option<Instant>> {
    read_clock(std::io::stdin(), repository)
}

fn read_clock(mut descriptor: impl Read + AsFd, repository: &Path) -> Result<Option<Instant>> {
    if !fcntl_get_seals(descriptor.as_fd()).is_ok_and(|flags| flags.contains(CLOCK_SEALS)) {
        return Ok(None);
    }
    let sampled = Instant::now();
    let now = monotonic_ns()?;
    let mut bytes = Vec::new();
    descriptor
        .by_ref()
        .take(MAX_WIRE + 1)
        .read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= MAX_WIRE,
        "sealed clock descriptor exceeds bound"
    );
    let wire: StepClock =
        serde_json::from_slice(&bytes).context("decode original ordinary step clock")?;
    let runtime = File::open("/proc/self/exe")?.metadata()?;
    ensure!(
        wire.schema_version == 1
            && wire.entry == "ordinary_hosted_gate_step"
            && wire.repository == repository
            && wire.runtime_device == runtime.dev()
            && wire.runtime_inode == runtime.ino()
            && wire.start_ns <= now,
        "ordinary clock is not the original executing Runtime/checkout"
    );
    let cutoff = wire
        .start_ns
        .checked_add(STEP_NS)
        .context("hosted cutoff overflows")?;
    let remaining = cutoff
        .checked_sub(now)
        .filter(|value| *value > 0)
        .context("original ordinary hosted step has already expired")?;
    Ok(Some(sampled + Duration::from_nanos(remaining)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::{Command, Stdio};

    #[test]
    #[ignore = "sealed step-clock child fixture"]
    fn sealed_step_clock_child() {
        let repository = std::env::current_dir().unwrap().canonicalize().unwrap();
        let deadline = receive(&repository).unwrap().unwrap();
        assert!(
            deadline.saturating_duration_since(Instant::now())
                < Duration::from_secs(
                    cockpit_verification::workflow_structure::ORDINARY_LINUX_GATE_STEP_SECONDS
                )
        );
        eprintln!("owned clock accepted");
    }

    #[test]
    fn original_clock_survives_reexec_and_refuses_other_checkout() {
        let first = tempfile::tempdir().unwrap();
        let wrong = tempfile::tempdir().unwrap();
        let repo = first.path().canonicalize().unwrap();
        let runtime = std::env::current_exe().unwrap();
        let child = |target: &Path| {
            let clock = OriginalStepStart::observe()
                .unwrap()
                .seal(&repo, &runtime)
                .unwrap();
            Command::new(&runtime)
                .args(["--exact", "local_repository_gates::hosted::ordinary_step_clock::tests::sealed_step_clock_child", "--ignored", "--nocapture"])
                .current_dir(target)
                .stdin(Stdio::from(clock))
                .output().unwrap()
        };
        let pass = child(&repo);
        assert!(pass.status.success(), "{pass:?}");
        assert!(
            std::str::from_utf8(&pass.stderr)
                .unwrap()
                .contains("owned clock accepted")
        );
        assert!(!child(wrong.path()).status.success());
        assert!(
            read_clock(File::open("/dev/null").unwrap(), &repo)
                .unwrap()
                .is_none()
        );
    }
}
