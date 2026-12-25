use super::full_fallback_admission::VerifiedLineage;
use super::hosted::ordinary_owner::OwnerFailureStage;
use anyhow::{Context, Result, ensure};
use cockpit_git::{GitRepository, MAX_BOUNDED_GIT_OUTPUT_BYTES, with_observation_deadline};
use cockpit_verification::gate_plan::GatePlan;
use rustix::{
    fs::{SealFlags, fcntl_get_seals},
    time::{ClockId, clock_gettime},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    os::{fd::AsFd, unix::fs::MetadataExt},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const CHALLENGE_LIMIT: u64 = 32 * 1024;
const ROUTE_FILE: &str = "ordinary-route.json";
const ROUTE_LIMIT: usize = 1024 * 1024;
const MAX_BUDGET_MS: u64 =
    cockpit_verification::workflow_structure::ORDINARY_LINUX_GATE_STEP_MILLIS;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct WorkspaceLaneBinding {
    pub(super) route: GatePlan,
    pub(super) tested_revision: String,
    tested_tree: String,
    tested_base: String,
    pub(super) impact_digest: String,
}

impl WorkspaceLaneBinding {
    pub(super) fn from_admitted(
        route: &GatePlan,
        tested_revision: &str,
        tested_tree: &str,
        tested_base: &str,
        impact_digest: &str,
    ) -> Self {
        Self {
            route: route.clone(),
            tested_revision: tested_revision.into(),
            tested_tree: tested_tree.into(),
            tested_base: tested_base.into(),
            impact_digest: impact_digest.into(),
        }
    }

    pub(super) fn binding_digest(&self) -> String {
        digest(&serde_json::to_vec(self).expect("verified workspace lane binding is serializable"))
    }

    pub(super) fn route_bytes(&self) -> Result<Vec<u8>> {
        let bytes = serde_json::to_vec(&self.route)?;
        ensure_route_bound(&bytes)?;
        Ok(bytes)
    }

    pub(super) fn reference(&self) -> Result<WorkspaceLaneReference> {
        Ok(WorkspaceLaneReference {
            route_digest: digest(&self.route_bytes()?),
            tested_revision: self.tested_revision.clone(),
            tested_tree: self.tested_tree.clone(),
            tested_base: self.tested_base.clone(),
            impact_digest: self.impact_digest.clone(),
        })
    }

    pub(super) fn stage_route(&self, workspace: &Path) -> Result<()> {
        use std::os::unix::fs::OpenOptionsExt;
        let lease = workspace.parent().context("owned workspace has no lease")?;
        let bytes = self.route_bytes()?;
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o400)
            .open(lease.join(ROUTE_FILE))?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        Ok(())
    }
}

fn ensure_route_bound(bytes: &[u8]) -> Result<()> {
    ensure!(
        !bytes.is_empty() && bytes.len() <= ROUTE_LIMIT,
        "owned ordinary route exceeds the private receipt limit"
    );
    Ok(())
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct WorkspaceLaneReference {
    route_digest: String,
    pub(super) tested_revision: String,
    tested_tree: String,
    tested_base: String,
    pub(super) impact_digest: String,
}

impl WorkspaceLaneReference {
    pub(super) fn bind_route(&self, route: GatePlan) -> Result<WorkspaceLaneBinding> {
        let bytes = serde_json::to_vec(&route)?;
        ensure_route_bound(&bytes)?;
        ensure!(
            self.route_digest == digest(&bytes),
            "owned ordinary route differs from the admitted parent digest"
        );
        Ok(WorkspaceLaneBinding::from_admitted(
            &route,
            &self.tested_revision,
            &self.tested_tree,
            &self.tested_base,
            &self.impact_digest,
        ))
    }

    fn read_staged_route(&self, lease: &Path) -> Result<WorkspaceLaneBinding> {
        use std::os::unix::fs::OpenOptionsExt;
        let file = fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(lease.join(ROUTE_FILE))?;
        let metadata = file.metadata()?;
        ensure!(
            metadata.is_file()
                && metadata.uid() == rustix::process::geteuid().as_raw()
                && metadata.mode() & 0o777 == 0o400
                && metadata.len() <= ROUTE_LIMIT as u64,
            "owned ordinary receipt is not a bounded private regular file"
        );
        let mut bytes = Vec::new();
        file.take(ROUTE_LIMIT as u64 + 1).read_to_end(&mut bytes)?;
        ensure_route_bound(&bytes)?;
        ensure!(
            digest(&bytes) == self.route_digest,
            "owned ordinary route file differs from the admitted parent digest"
        );
        self.bind_route(serde_json::from_slice(&bytes)?)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct WorkspaceChallenge {
    schema_version: u32,
    nonce: String,
    binding: WorkspaceLaneReference,
    prefix_digest: String,
    cutoff_monotonic_ms: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct WorkspaceObservation {
    schema_version: u32,
    nonce: String,
    challenge_digest: String,
    coverage_digest: String,
    coverage_json: String,
}

pub(crate) fn run_stdio() -> i32 {
    match observe_owned_workspace() {
        Ok(result) => {
            match serde_json::to_writer(std::io::stdout().lock(), &result).and_then(|()| {
                std::io::stdout()
                    .lock()
                    .write_all(b"\n")
                    .map_err(serde_json::Error::io)
            }) {
                Ok(()) => 0,
                Err(error) => {
                    eprintln!("cannot deliver private workspace observation: {error}");
                    1
                }
            }
        }
        Err(error) => {
            eprintln!("private workspace lane refused: {error:#}");
            2
        }
    }
}

fn observe_owned_workspace() -> Result<WorkspaceObservation> {
    let bytes = read_supervised_challenge()?;
    receive_owned(&bytes)
}

pub(super) fn receive_owned_json(bytes: &[u8]) -> Result<serde_json::Value> {
    Ok(serde_json::to_value(receive_owned(bytes)?)?)
}

fn receive_owned(bytes: &[u8]) -> Result<WorkspaceObservation> {
    let challenge: WorkspaceChallenge =
        serde_json::from_slice(bytes).context("decode fixed workspace challenge")?;
    let deadline = challenge_deadline(&challenge)?;
    let current = std::env::current_dir()?.canonicalize()?;
    let (capture, binding) = verify_private_source(&challenge, &current, deadline)?;
    let report = super::ordinary_progress::emit(
        &challenge.nonce,
        crate::workspace_package_runner::WORKSPACE_PACKAGE_GATE_ID,
        deadline,
        || {
            super::super::workspace_package_runner::run_owned_complete_workspace(
                &current,
                &capture.join("report.json"),
                &binding.tested_revision,
                deadline,
            )
        },
    )
    .context(OwnerFailureStage::WorkspaceExecution)?;
    verify_exact_source(&binding, &current, deadline)?;
    ensure!(
        Instant::now() < deadline,
        "owned workspace observation missed the original cutoff"
    );
    Ok(WorkspaceObservation {
        schema_version: 1,
        nonce: challenge.nonce,
        challenge_digest: digest(bytes),
        coverage_digest: digest(&report),
        coverage_json: String::from_utf8(report)?,
    })
}

pub(super) fn read_supervised_challenge() -> Result<Vec<u8>> {
    let parent = rustix::process::getppid().context("private workspace lane has no supervisor")?;
    let parent = PathBuf::from(format!("/proc/{}", parent.as_raw_nonzero()));
    let own = fs::metadata("/proc/self/exe")?;
    let supervisor = fs::metadata(parent.join("exe"))?;
    ensure!(
        own.dev() == supervisor.dev() && own.ino() == supervisor.ino(),
        "private workspace lane does not have the exact Runtime supervisor"
    );
    let cmdline = fs::read(parent.join("cmdline"))?;
    let mut args = cmdline.split(|byte| *byte == 0);
    args.next();
    ensure!(
        args.next() == Some(b"__verification-supervisor".as_slice()),
        "private workspace lane requires the existing dedicated supervisor"
    );
    let stdin = std::io::stdin();
    let seals =
        fcntl_get_seals(stdin.as_fd()).context("private workspace challenge is not sealed")?;
    ensure!(
        seals.contains(SealFlags::WRITE | SealFlags::GROW | SealFlags::SHRINK | SealFlags::SEAL),
        "private workspace challenge lacks its required seals"
    );
    let mut bytes = Vec::new();
    stdin.take(CHALLENGE_LIMIT + 1).read_to_end(&mut bytes)?;
    ensure!(
        !bytes.is_empty() && bytes.len() as u64 <= CHALLENGE_LIMIT,
        "private workspace challenge exceeded its input bound"
    );
    Ok(bytes)
}

fn challenge_deadline(challenge: &WorkspaceChallenge) -> Result<Instant> {
    owned_deadline(
        challenge.schema_version,
        &challenge.nonce,
        &challenge.binding.impact_digest,
        &challenge.prefix_digest,
        challenge.cutoff_monotonic_ms,
    )
}

pub(super) fn owned_deadline(
    schema: u32,
    nonce: &str,
    impact_digest: &str,
    prefix_digest: &str,
    cutoff_ms: u64,
) -> Result<Instant> {
    let start = Instant::now();
    let now = clock_gettime(ClockId::Monotonic);
    let now_ms = u64::try_from(now.tv_sec)?
        .checked_mul(1000)
        .and_then(|s| s.checked_add(u64::try_from(now.tv_nsec).ok()?.div_ceil(1_000_000)))
        .context("invalid monotonic clock")?;
    let remaining = cutoff_ms.saturating_sub(now_ms);
    ensure!(
        schema == 1
            && nonce.len() == 64
            && lowercase_hex(nonce)
            && expected_digest(impact_digest)
            && expected_digest(prefix_digest)
            && (1..=MAX_BUDGET_MS).contains(&remaining),
        "private workspace challenge lacks an exact nonce, proof, or live cutoff"
    );
    start
        .checked_add(Duration::from_millis(remaining))
        .context("private workspace deadline overflow")
}

fn verify_private_source(
    challenge: &WorkspaceChallenge,
    source: &Path,
    deadline: Instant,
) -> Result<(PathBuf, WorkspaceLaneBinding)> {
    let lease = source.parent().context("missing private workspace lease")?;
    let lease_meta = fs::symlink_metadata(lease)?;
    let validate_lease = || -> Result<()> {
        ensure!(
            source.file_name().is_some_and(|name| name == "source")
                && lease.parent() == Some(Path::new("/tmp"))
                && lease
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| { name.starts_with("cockpit-owned-ordinary-lane-") })
                && lease_meta.is_dir()
                && lease_meta.mode() & 0o777 == 0o700
                && lease_meta.uid() == rustix::process::geteuid().as_raw(),
            "private workspace lane cannot use a normal checkout or shared lease"
        );
        Ok(())
    };
    validate_lease().context(OwnerFailureStage::WorkspaceLease)?;
    let private_directory = |name: &str| -> Result<PathBuf> {
        let path = lease.join(name);
        ensure!(
            path.is_dir() && path.canonicalize()? == path,
            "private workspace directory is missing or redirected"
        );
        Ok(path)
    };
    let capture = private_directory("capture")?;
    let cargo = private_directory("cargo")?;
    let target = private_directory("target")?;
    ensure!(
        std::env::var_os("CARGO_HOME").as_deref() == Some(cargo.as_os_str())
            && std::env::var_os("CARGO_TARGET_DIR").as_deref() == Some(target.as_os_str())
            && std::env::var_os("TMPDIR").as_deref() == Some(capture.as_os_str())
            && std::env::var_os("CARGO_NET_OFFLINE").as_deref()
                == Some(std::ffi::OsStr::new("true"))
            && std::env::var_os("AI_COCKPIT_PROCESS_OBSERVER_RUNNER_SHA256").is_some(),
        "private workspace lane lacks offline private Cargo/output custody or the exact hosted observer"
    );
    ensure!(
        source.join("target").is_dir()
            && source.join("target").canonicalize()? == source.join("target"),
        "private workspace observer target path is missing or redirected"
    );
    let binding = challenge.binding.read_staged_route(lease)?;
    verify_exact_source(&binding, source, deadline)?;
    Ok((capture, binding))
}

pub(super) fn verify_exact_source(
    binding: &WorkspaceLaneBinding,
    source: &Path,
    deadline: Instant,
) -> Result<()> {
    VerifiedLineage::admit(&binding.route, &binding.tested_revision, source, deadline)?;
    let git = GitRepository::discover(source)?;
    let snapshot = with_observation_deadline(deadline, || {
        git.source_snapshot_bounded(MAX_BOUNDED_GIT_OUTPUT_BYTES)
    })?;
    let tested_base = if binding.route.stage == "pull_request" {
        with_observation_deadline(deadline, || {
            git.commit_parent_oids_bounded(&binding.tested_revision, 64 * 1024)
        })?
        .into_iter()
        .next()
        .context("owned tested merge lacks its base parent")?
    } else {
        binding.route.base_revision.clone()
    };
    let manifest = source.join("tests/ci/repository_gate_manifest.json");
    let bytes = crate::read_bounded_regular(source, &manifest)?;
    let registered = crate::repository_gate_inventory::parse_manifest(&bytes)?;
    let partition = super::workspace_fallback_partition::plan(
        &binding.route,
        &registered.gates,
        &binding.tested_revision,
        true,
    );
    ensure!(
        snapshot.changed_paths.is_empty()
            && snapshot.head.as_deref() == Some(&binding.tested_revision)
            && GitRepository::commit_tree_oid_until(source, &binding.tested_revision, deadline)?
                == binding.tested_tree
            && binding.route.manifest_digest == digest(&bytes)
            && tested_base == binding.tested_base
            && matches!(binding.route.risk.as_str(), "low" | "medium" | "normal")
            && binding.route.contract_path.is_none()
            && binding.route.contract_digest.is_none()
            && partition.is_some(),
        "private workspace source, manifest, or ordinary gate partition changed"
    );
    Ok(())
}

fn expected_digest(text: &str) -> bool {
    text.strip_prefix("sha256:")
        .is_some_and(|hex| hex.len() == 64 && lowercase_hex(hex))
}

fn lowercase_hex(text: &str) -> bool {
    text.bytes()
        .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
}

pub(super) fn digest(bytes: &[u8]) -> String {
    format!("sha256:{:x}", Sha256::digest(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::local_repository_gates::{
        admitted_phase_tests::registered_fixture,
        workspace_fallback_partition::same_job::verified_merge_fixture,
    };

    #[test]
    fn owned_workspace_capsule_rejects_wrong_history_or_deadline_before_runner() {
        let (fixture, base, head, tested) = verified_merge_fixture();
        let source = fixture.path().canonicalize().unwrap();
        let mut prepared = registered_fixture(source.clone(), tested.clone());
        prepared.route.base_revision = base;
        prepared.route.head_revision = head;
        prepared.route.risk = "normal".into();
        let deadline = Instant::now() + Duration::from_secs(5);
        let tree = GitRepository::commit_tree_oid_until(&source, &tested, deadline).unwrap();
        let git = GitRepository::discover(&source).unwrap();
        let tested_base = git
            .commit_parent_oids_bounded(&tested, 64 * 1024)
            .unwrap()
            .remove(0);
        let mut binding = WorkspaceLaneBinding::from_admitted(
            &prepared.route,
            &tested,
            &tree,
            &tested_base,
            &digest(b"test binding"),
        );
        verify_exact_source(&binding, &source, deadline).unwrap();
        binding.tested_base = tested.clone();
        assert!(verify_exact_source(&binding, &source, deadline).is_err());
        binding.tested_base = tested_base;
        binding.route.stage = "release".into();
        assert!(verify_exact_source(&binding, &source, deadline).is_err());
        let now = clock_gettime(ClockId::Monotonic);
        let stale = WorkspaceChallenge {
            schema_version: 1,
            nonce: "1".repeat(64),
            binding: binding.reference().unwrap(),
            prefix_digest: digest(b"one prefix"),
            cutoff_monotonic_ms: u64::try_from(now.tv_sec).unwrap() * 1000,
        };
        assert!(challenge_deadline(&stale).is_err());
    }

    #[test]
    fn staged_route_reference_checks_bytes_size_and_nofollow_before_decoding() {
        use std::os::unix::fs::{OpenOptionsExt, symlink};

        let lease = tempfile::tempdir().unwrap();
        let source = lease.path().join("source");
        fs::create_dir(&source).unwrap();
        let route = registered_fixture(source.clone(), "1".repeat(40)).route;
        let binding = WorkspaceLaneBinding::from_admitted(
            &route,
            &"1".repeat(40),
            &"2".repeat(40),
            &"3".repeat(40),
            &digest(b"impact"),
        );
        let reference = binding.reference().unwrap();
        binding.stage_route(&source).unwrap();
        assert!(
            binding.stage_route(&source).is_err(),
            "do not overwrite the staged route"
        );
        assert_eq!(
            reference.read_staged_route(lease.path()).unwrap().route,
            route
        );
        let mut wrong = route.clone();
        wrong.changed_paths.push("original/lookup.rs".into());
        assert!(reference.bind_route(wrong.clone()).is_err());

        let staged = lease.path().join(ROUTE_FILE);
        fs::remove_file(&staged).unwrap();
        let target = lease.path().join("other.json");
        fs::write(&target, binding.route_bytes().unwrap()).unwrap();
        symlink(&target, &staged).unwrap();
        assert!(reference.read_staged_route(lease.path()).is_err());
        fs::remove_file(&staged).unwrap();
        let write = |bytes: &[u8]| {
            let mut f = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o400)
                .open(&staged)
                .unwrap();
            f.write_all(bytes).unwrap();
        };
        write(&serde_json::to_vec(&wrong).unwrap());
        assert!(
            reference
                .read_staged_route(lease.path())
                .err()
                .unwrap()
                .to_string()
                .contains("parent digest")
        );
        fs::remove_file(&staged).unwrap();
        write(&vec![b'X'; ROUTE_LIMIT + 1]);
        assert!(
            reference
                .read_staged_route(lease.path())
                .err()
                .unwrap()
                .to_string()
                .contains("bounded")
        );
        fs::remove_file(&staged).unwrap();
        wrong.changed_paths.push("x".repeat(ROUTE_LIMIT + 1));
        let oversized = WorkspaceLaneBinding::from_admitted(
            &wrong,
            &"1".repeat(40),
            &"2".repeat(40),
            &"3".repeat(40),
            &digest(b"impact"),
        );
        assert!(oversized.stage_route(&source).is_err());
        assert!(!staged.exists());
    }

    #[test]
    fn owned_workspace_created_private_reaches_native_cargo_preflight_in_a_child() {
        use super::super::workspace_isolated_materialization_core::PrivateWorkspace;
        use std::os::unix::fs::{PermissionsExt, symlink};
        use std::process::{Command, Stdio};

        let (fixture, base, head, tested) = verified_merge_fixture();
        let origin = fixture.path().canonicalize().unwrap();
        let mut prepared = registered_fixture(origin.clone(), tested.clone());
        prepared.route.base_revision = base;
        prepared.route.head_revision = head;
        prepared.route.risk = "normal".into();
        let deadline = Instant::now() + Duration::from_secs(20);
        let git = GitRepository::discover(&origin).unwrap();
        let tested_base = git
            .commit_parent_oids_bounded(&tested, 64 * 1024)
            .unwrap()
            .remove(0);
        let tested_tree = GitRepository::commit_tree_oid_until(&origin, &tested, deadline).unwrap();
        let binding = WorkspaceLaneBinding::from_admitted(
            &prepared.route,
            &tested,
            &tested_tree,
            &tested_base,
            &digest(b"lease fixture impact"),
        );
        let workspace =
            PrivateWorkspace::materialize_with_options(&origin, &tested, deadline, true, true)
                .unwrap();
        let lease = workspace.lease.path().canonicalize().unwrap();
        assert_eq!(
            fs::metadata(&lease).unwrap().mode() & 0o777,
            0o700,
            "lease must be private at allocation"
        );
        fs::create_dir(workspace.source.join("target")).unwrap();
        binding.stage_route(&workspace.source).unwrap();
        let programs = lease.join("programs");
        fs::create_dir(&programs).unwrap();
        symlink("/usr/bin/git", programs.join("git")).unwrap();
        let clock = clock_gettime(ClockId::Monotonic);
        let cutoff = u64::try_from(clock.tv_sec).unwrap() * 1000 + 8_000;
        let request = serde_json::json!({
            "schemaVersion": 1, "nonce": "a".repeat(64), "binding": binding.reference().unwrap(),
            "prefixDigest": digest(b"prefix"), "cutoffMonotonicMs": cutoff,
        });
        let request_path = lease.join("fixture-request.json");
        fs::write(&request_path, serde_json::to_vec(&request).unwrap()).unwrap();
        let invoke = || {
            let output = Command::new(std::env::current_exe().unwrap())
                .args([
                    "--ignored",
                    "--exact",
                    "local_repository_gates::ordinary_workspace_lane::tests::owned_workspace_receiver_fixture_child",
                    "--nocapture",
                ])
                .current_dir(&workspace.source)
                .env("PATH", &programs)
                .env("CARGO_HOME", &workspace.cargo)
                .env("CARGO_TARGET_DIR", &workspace.target)
                .env("TMPDIR", &workspace.capture)
                .env("CARGO_NET_OFFLINE", "true")
                .env(
                    "AI_COCKPIT_PROCESS_OBSERVER_RUNNER_SHA256",
                    digest(b"fixture observer"),
                )
                .stdin(Stdio::from(fs::File::open(&request_path).unwrap()))
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
            String::from_utf8(output.stderr).unwrap()
        };
        fs::set_permissions(&lease, fs::Permissions::from_mode(0o755)).unwrap();
        let broad = invoke();
        assert!(
            broad.contains("private workspace lane cannot use a normal checkout or shared lease"),
            "{broad}"
        );
        assert!(!broad.contains("workspace_metadata:"), "{broad}");
        fs::set_permissions(&lease, fs::Permissions::from_mode(0o700)).unwrap();
        let private = invoke();
        assert!(private.contains("workspace_metadata:"), "{private}");
        assert!(
            !private.contains("normal checkout or shared lease"),
            "{private}"
        );
        assert!(!workspace.capture.join("report.json").exists());
        workspace.cleanup().unwrap();
    }

    #[test]
    #[ignore = "child of the exact owned Workspace native fixture"]
    fn owned_workspace_receiver_fixture_child() {
        let mut bytes = Vec::new();
        std::io::stdin()
            .take(CHALLENGE_LIMIT + 1)
            .read_to_end(&mut bytes)
            .unwrap();
        assert!(!bytes.is_empty() && bytes.len() as u64 <= CHALLENGE_LIMIT);
        let error = receive_owned(&bytes)
            .err()
            .expect("fixture intentionally has no Cargo executable");
        eprintln!("{error:#}");
    }

    #[test]
    fn normal_stdin_can_never_reach_the_owned_workspace_runner() {
        assert!(observe_owned_workspace().is_err());
    }
}
