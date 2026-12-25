#![allow(dead_code)]

use super::*;
use crate::workspace_package_runner::owned_failure::{
    OwnedWorkspaceFailure, OwnedWorkspaceFailures,
};
use rustix::{
    fs::{MemfdFlags, SealFlags, fcntl_add_seals, fcntl_get_seals, memfd_create},
    process::{Pid, Signal, kill_process},
};
use serde::{Deserialize, Serialize};
use std::{
    io::{Read, Seek, SeekFrom},
    os::{
        fd::AsFd,
        unix::{
            fs::{FileExt, MetadataExt},
            process::ExitStatusExt,
        },
    },
    process::{Child, ExitStatus},
};

const MAX_OWNER_LIFETIME: Duration =
    Duration::from_secs(cockpit_verification::workflow_structure::ORDINARY_LINUX_GATE_STEP_SECONDS);
const MAX_REQUEST_BYTES: u64 = 80 * 1024;
const MAX_INNER_BYTES: usize = 32 * 1024;
const MAX_OUTPUT_BYTES: u64 = 32 * 1024 * 1024;
const CLEANUP_GRACE: Duration = Duration::from_secs(2);
const OWNER_SEALS: SealFlags = SealFlags::WRITE
    .union(SealFlags::GROW)
    .union(SealFlags::SHRINK)
    .union(SealFlags::SEAL);

#[derive(Debug, thiserror::Error)]
#[error("bounded Workspace failure: {0:?}")]
pub(super) struct WorkspaceFailureDiagnostic(
    pub(super) Option<OwnedWorkspaceFailure>,
    pub(super) Option<OwnedWorkspaceFailures>,
);

#[derive(Clone, Copy, Serialize, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
enum OwnedOrdinaryLane {
    Main,
    Workspace,
}

impl OwnedOrdinaryLane {
    fn name(self) -> &'static str {
        match self {
            Self::Main => "Main",
            Self::Workspace => "Workspace",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(in crate::local_repository_gates) enum OwnerFailureStage {
    ParentIdentity,
    Challenge,
    WorkspaceLease,
    WorkspaceExecution,
    MainPreflight,
    MainExecution,
    ChildCleanup,
}

impl OwnerFailureStage {
    const MARKER: &'static str = "COCKPIT_ORDINARY_OWNER_STAGE:";

    fn code(self) -> &'static str {
        match self {
            Self::ParentIdentity => "parent_identity",
            Self::Challenge => "challenge",
            Self::WorkspaceLease => "workspace_lease",
            Self::WorkspaceExecution => "workspace_execution",
            Self::MainPreflight => "main_preflight",
            Self::MainExecution => "main_execution",
            Self::ChildCleanup => "child_cleanup",
        }
    }

    fn from_marker(line: &str) -> Option<&'static str> {
        let code = line.strip_prefix(Self::MARKER)?;
        [
            Self::ParentIdentity,
            Self::Challenge,
            Self::WorkspaceLease,
            Self::WorkspaceExecution,
            Self::MainPreflight,
            Self::MainExecution,
            Self::ChildCleanup,
        ]
        .into_iter()
        .map(Self::code)
        .find(|allowed| *allowed == code)
    }
}

impl std::fmt::Display for OwnerFailureStage {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.code())
    }
}

impl std::error::Error for OwnerFailureStage {}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Delegation {
    lane: OwnedOrdinaryLane,
    request: String,
}

pub(crate) fn dispatch_delegated_owner() -> Option<i32> {
    let stdin = std::io::stdin();
    if !fcntl_get_seals(stdin.as_fd()).is_ok_and(|seals| seals.contains(OWNER_SEALS)) {
        return None;
    }
    Some(match delegate(stdin) {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("ordinary owner refused or did not complete: {error:#}");
            if let Some(failures) = error.downcast_ref::<OwnedWorkspaceFailures>()
                && let Ok(line) = failures.line()
            {
                eprintln!("{line}");
            }
            if let Some(failure) = error.downcast_ref::<OwnedWorkspaceFailure>()
                && let Ok(line) = failure.line()
            {
                eprintln!("{line}");
            }
            if let Some(stage) = error.downcast_ref::<OwnerFailureStage>() {
                eprintln!("{}{}", OwnerFailureStage::MARKER, stage.code());
            }
            1
        }
    })
}

fn verify_parent_entry() -> Result<()> {
    let parent = rustix::process::getppid().context("ordinary owner lacks a live parent")?;
    let root = PathBuf::from(format!("/proc/{}", parent.as_raw_nonzero()));
    let parent_exe = fs::metadata(root.join("exe"))?;
    let own_exe = fs::metadata("/proc/self/exe")?;
    let arguments = fs::read(root.join("cmdline"))?;
    let mut parts = arguments.split(|byte| *byte == 0).skip(1);
    ensure!(
        own_exe.dev() == parent_exe.dev()
            && own_exe.ino() == parent_exe.ino()
            && parts.next() == Some(b"__repository-gate-execute".as_slice())
            && parts.next() == Some(b"--hosted-session".as_slice())
            && parts.next() == Some(b"--repo".as_slice()),
        "delegated ordinary owner requires the exact hosted Runtime parent"
    );
    Ok(())
}

fn delegate(stdin: impl Read) -> Result<()> {
    verify_parent_entry().context(OwnerFailureStage::ParentIdentity)?;
    let mut bytes = Vec::new();
    stdin.take(MAX_REQUEST_BYTES + 1).read_to_end(&mut bytes)?;
    ensure!(
        (bytes.len() as u64) <= MAX_REQUEST_BYTES,
        "ordinary delegation exceeds input bound"
    );
    let delegation: Delegation =
        serde_json::from_slice(&bytes).context(OwnerFailureStage::Challenge)?;
    ensure!(
        delegation.request.len() <= MAX_INNER_BYTES,
        "ordinary inner input exceeds its bound"
    );
    let bytes = delegation.request.as_bytes();
    let observed = match delegation.lane {
        OwnedOrdinaryLane::Main => super::ordinary_main::receive_owned(bytes),
        OwnedOrdinaryLane::Workspace => {
            let _owner = session::enter()?;
            super::super::ordinary_workspace_lane::receive_owned_json(bytes)
        }
    };
    cockpit_verification::composition::reap_composition_supervisor_descendants()
        .map_err(anyhow::Error::msg)
        .context("ordinary fixed owner could not prove descendant cleanup")
        .context(OwnerFailureStage::ChildCleanup)?;
    let observed = observed?;
    match delegation.lane {
        OwnedOrdinaryLane::Main => {
            println!("COCKPIT_OWNED_MAIN_TERMINAL:{observed}");
            ensure!(
                observed["phase"]["complete"] == true,
                OwnerFailureStage::MainExecution
            );
        }
        OwnedOrdinaryLane::Workspace => println!("{observed}"),
    }
    Ok(())
}

#[derive(Debug, thiserror::Error)]
#[error("ordinary Main terminal is incomplete and grants no coverage")]
pub(super) struct MainFailureDiagnostic(pub(super) Option<Value>);

#[derive(Debug, thiserror::Error)]
#[error("ordinary cutoff progress is partial and grants no coverage")]
pub(super) struct CutoffProgress(pub(super) Value);

pub(super) struct ProgressBinding<'a> {
    pub(super) main_nonce: &'a str,
    pub(super) main_challenge_digest: &'a str,
    pub(super) workspace_nonce: &'a str,
    pub(super) main_gates: &'a [&'a str],
}

fn observe_cutoff(owners: &mut [OwnerProcess], binding: ProgressBinding<'_>) -> CutoffProgress {
    let lanes: Vec<_> = owners
        .iter_mut()
        .map(|owner| {
            let workspace_gate = [crate::workspace_package_runner::WORKSPACE_PACKAGE_GATE_ID];
            let (nonce, gates) = match owner.lane {
                OwnedOrdinaryLane::Main => (binding.main_nonce, binding.main_gates),
                OwnedOrdinaryLane::Workspace => {
                    (binding.workspace_nonce, workspace_gate.as_slice())
                }
            };
            let invocations = super::super::ordinary_progress::read(
                &owner.stderr,
                nonce,
                gates,
                MAX_OWNER_LIFETIME.as_millis(),
                MAX_OUTPUT_BYTES,
            );
            let state = owner.child.try_wait();
            json!({
                "lane": owner.lane,
                "ownerObservation": match state {
                    Ok(None) => "active_before_cleanup",
                    Ok(Some(_)) => "exit_observed_before_cleanup",
                    Err(_) => "unknown_before_cleanup",
                },
                "lastInvocation": invocations.as_ref().and_then(|log| log.last()),
                "observedInvocations": invocations
            })
        })
        .collect();
    CutoffProgress(json!(lanes))
}

struct OwnerProcess {
    lane: OwnedOrdinaryLane,
    child: Child,
    stdout: fs::File,
    stderr: fs::File,
    terminal: Option<ExitStatus>,
}

impl OwnerProcess {
    fn spawn(
        lane: OwnedOrdinaryLane,
        cwd: &Path,
        request: Vec<u8>,
        environment: &[(OsString, OsString)],
        capture: &Path,
        deadline: Instant,
    ) -> Result<Self> {
        remaining_owner_time(deadline)?;
        let request = String::from_utf8(request)?;
        ensure!(
            request.len() <= MAX_INNER_BYTES && cwd.canonicalize()? == cwd,
            "invalid private owner source or request"
        );
        let buffer = serde_json::to_vec(&Delegation { lane, request })?;
        ensure!(
            buffer.len() as u64 <= MAX_REQUEST_BYTES,
            "invalid delegation envelope"
        );
        let mut descriptor = fs::File::from(memfd_create(
            c"cockpit-ordinary-owner",
            MemfdFlags::CLOEXEC | MemfdFlags::ALLOW_SEALING,
        )?);
        descriptor.write_all(&buffer)?;
        descriptor.seek(SeekFrom::Start(0))?;
        fcntl_add_seals(&descriptor, OWNER_SEALS)?;
        let stdout = tempfile::tempfile_in(capture)?;
        let stderr = tempfile::tempfile_in(capture)?;
        remaining_owner_time(deadline)?;
        let mut command = Command::new("/proc/self/exe");
        command
            .arg("__verification-supervisor")
            .current_dir(cwd)
            .envs(environment.iter().cloned());
        bind_pair_process_observer_lock(&mut command, capture);
        let child = command
            .stdin(Stdio::from(descriptor))
            .stdout(Stdio::from(stdout.try_clone()?))
            .stderr(Stdio::from(stderr.try_clone()?))
            .spawn()?;
        Ok(Self {
            lane,
            child,
            stdout,
            stderr,
            terminal: None,
        })
    }

    fn observe(&mut self) -> Result<()> {
        if self.terminal.is_none() {
            self.terminal = self.child.try_wait()?;
        }
        ensure!(
            self.stdout.metadata()?.len() <= MAX_OUTPUT_BYTES
                && self.stderr.metadata()?.len() <= MAX_OUTPUT_BYTES,
            "fixed ordinary owner exceeded its output limit"
        );
        Ok(())
    }

    fn failure_details(&self) -> Option<(&'static str, WorkspaceFailureDiagnostic)> {
        let limit = OwnedWorkspaceFailures::MAX_FRAME_BYTES as u64 + 4096;
        let bytes = self.stderr.metadata().ok()?.len();
        let start = bytes.saturating_sub(limit);
        let mut tail = vec![0; usize::try_from(bytes.saturating_sub(start)).ok()?];
        self.stderr.read_exact_at(&mut tail, start).ok()?;
        let mut lines = tail.strip_suffix(b"\n")?.rsplit(|byte| *byte == b'\n');
        let stage = OwnerFailureStage::from_marker(std::str::from_utf8(lines.next()?).ok()?)?;
        let (first, batch) =
            if self.lane == OwnedOrdinaryLane::Workspace && stage == "workspace_execution" {
                let first = OwnedWorkspaceFailure::parse(std::str::from_utf8(lines.next()?).ok()?);
                let batch = lines
                    .next()
                    .and_then(|line| std::str::from_utf8(line).ok())
                    .and_then(OwnedWorkspaceFailures::parse)
                    .filter(|batch| batch.groups.first() == first.as_ref());
                (first, batch)
            } else {
                (None, None)
            };
        Some((stage, WorkspaceFailureDiagnostic(first, batch)))
    }

    fn main_failure(&self, binding: &ProgressBinding<'_>) -> MainFailureDiagnostic {
        let failure = || {
            const PREFIX: &[u8] = b"COCKPIT_OWNED_MAIN_TERMINAL:";
            let len = self.stdout.metadata().ok()?.len();
            let tail_start = len.saturating_sub(2 * 1024 * 1024 + PREFIX.len() as u64 + 2);
            let mut frame = vec![0; usize::try_from(len - tail_start).ok()?];
            self.stdout.read_exact_at(&mut frame, tail_start).ok()?;
            let terminal = frame
                .strip_suffix(b"\n")?
                .rsplit(|byte| *byte == b'\n')
                .next()?;
            if tail_start != 0 && terminal.len() + 1 == frame.len() {
                return None;
            }
            let terminal = serde_json::from_slice(terminal.strip_prefix(PREFIX)?).ok()?;
            crate::local_repository_gates::ordinary_diagnostics::main_gate_failure(
                binding.main_gates,
                binding.main_nonce,
                binding.main_challenge_digest,
                &terminal,
            )
        };
        MainFailureDiagnostic(failure())
    }

    fn request_stop(&mut self) {
        if self.terminal.is_none()
            && let Some(pid) = Pid::from_raw(self.child.id() as i32)
        {
            let _ = kill_process(pid, Signal::TERM);
        }
    }

    fn finish(mut self) -> Result<Vec<u8>> {
        ensure!(
            self.terminal.is_some_and(|status| status.success()),
            "ordinary owner was not successful"
        );
        self.stdout.seek(SeekFrom::Start(0))?;
        let mut output = Vec::new();
        self.stdout
            .take(MAX_OUTPUT_BYTES + 1)
            .read_to_end(&mut output)?;
        ensure!(
            output.len() as u64 <= MAX_OUTPUT_BYTES,
            "ordinary owner output exceeds bound"
        );
        Ok(output)
    }
}

fn remaining_owner_time(deadline: Instant) -> Result<Duration> {
    let remaining = deadline.saturating_duration_since(Instant::now());
    ensure!(
        !remaining.is_zero() && remaining <= MAX_OWNER_LIFETIME,
        "fixed ordinary owner requires the original live hosted cutoff"
    );
    Ok(remaining)
}

fn stop_and_reap_pair(owners: &mut [OwnerProcess]) -> Result<()> {
    for owner in owners.iter_mut() {
        owner.request_stop();
    }
    let stop = Instant::now() + CLEANUP_GRACE;
    let hard_stop = stop + Duration::from_millis(250);
    let mut forced = false;
    loop {
        let mut pending = false;
        for owner in owners.iter_mut() {
            if owner.terminal.is_none() {
                owner.terminal = owner.child.try_wait()?;
                pending |= owner.terminal.is_none();
            }
        }
        if !pending {
            break;
        }
        if !forced && Instant::now() >= stop {
            for owner in owners.iter_mut().filter(|owner| owner.terminal.is_none()) {
                let _ = owner.child.kill();
            }
            forced = true;
        }
        ensure!(
            Instant::now() < hard_stop,
            "ordinary owner cleanup unconfirmed: exact child did not reap"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    cockpit_verification::composition::reap_composition_supervisor_descendants()
        .map_err(anyhow::Error::msg)
        .context("ordinary owner cleanup is unconfirmed")
}

fn bind_pair_process_observer_lock(command: &mut Command, capture: &Path) {
    command.env(
        "AI_COCKPIT_PROCESS_OBSERVER_LOCK",
        capture.join("ordinary-pair-process-observer.lock"),
    );
}

pub(super) struct OwnedPairOutput {
    pub(super) main: Vec<u8>,
    pub(super) workspace: Vec<u8>,
}

pub(super) fn run_pair(
    original: &Path,
    workspace: &Path,
    requests: [Vec<u8>; 2],
    progress: ProgressBinding<'_>,
    capture: &Path,
    deadline: Instant,
) -> Result<OwnedPairOutput> {
    let lease = workspace
        .parent()
        .context("ordinary workspace misses its isolated lease")?;
    ensure!(
        original != workspace,
        "ordinary owners cannot share a writable checkout"
    );
    let environment = [
        ("CARGO_HOME".into(), lease.join("cargo").into_os_string()),
        (
            "CARGO_TARGET_DIR".into(),
            lease.join("target").into_os_string(),
        ),
        ("TMPDIR".into(), lease.join("capture").into_os_string()),
        ("CARGO_NET_OFFLINE".into(), "true".into()),
        (
            "CARGO_REGISTRIES_CRATES_IO_PROTOCOL".into(),
            "sparse".into(),
        ),
        (
            "CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUNNER".into(),
            workspace
                .join("target/release/cockpit-process-observer-test-runner")
                .into_os_string(),
        ),
    ];
    let [main_request, workspace_request] = requests;
    let mut owners = vec![OwnerProcess::spawn(
        OwnedOrdinaryLane::Main,
        original,
        main_request,
        &[],
        capture,
        deadline,
    )?];
    match OwnerProcess::spawn(
        OwnedOrdinaryLane::Workspace,
        workspace,
        workspace_request,
        &environment,
        capture,
        deadline,
    ) {
        Ok(owner) => owners.push(owner),
        Err(error) => {
            stop_and_reap_pair(&mut owners).context("stop Main after Workspace could not start")?;
            return Err(error);
        }
    }
    observe_pair_with_progress(owners, deadline, Some(progress))
}

#[cfg(test)]
fn observe_pair(owners: Vec<OwnerProcess>, deadline: Instant) -> Result<OwnedPairOutput> {
    observe_pair_with_progress(owners, deadline, None)
}

fn observe_pair_with_progress(
    mut owners: Vec<OwnerProcess>,
    deadline: Instant,
    progress: Option<ProgressBinding<'_>>,
) -> Result<OwnedPairOutput> {
    let result = (|| {
        loop {
            remaining_owner_time(deadline)?;
            ensure!(!interrupted(), "ordinary owner was interrupted");
            for owner in &mut owners {
                owner.observe()?;
                if let Some(status) = owner.terminal.filter(|status| !status.success()) {
                    let (stage, detail) = owner
                        .failure_details()
                        .unwrap_or(("unclassified", WorkspaceFailureDiagnostic(None, None)));
                    let error = anyhow::anyhow!(
                        "ordinary {} worker failed (exit={:?}, signal={:?}, stage={})",
                        owner.lane.name(),
                        status.code(),
                        status.signal(),
                        stage
                    );
                    return Err(if owner.lane == OwnedOrdinaryLane::Workspace {
                        error.context(detail)
                    } else if stage == "main_execution"
                        && let Some(binding) = &progress
                    {
                        error.context(owner.main_failure(binding))
                    } else {
                        error
                    });
                }
            }
            if owners.iter().all(|owner| owner.terminal.is_some()) {
                return Ok::<_, anyhow::Error>(());
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    })();
    if let Err(error) = result {
        let error = if (Instant::now() >= deadline || interrupted())
            && let Some(binding) = progress
        {
            error.context(observe_cutoff(&mut owners, binding))
        } else {
            error
        };
        stop_and_reap_pair(&mut owners).context("fixed pair cleanup did not close")?;
        return Err(error);
    }
    remaining_owner_time(deadline)?;
    cockpit_verification::composition::reap_composition_supervisor_descendants()
        .map_err(anyhow::Error::msg)
        .context("ordinary parent could not prove all owned descendants stopped")?;
    let mut owners = owners.into_iter();
    let main = owners
        .next()
        .context("Main owner was not retained")?
        .finish()?;
    let workspace = owners
        .next()
        .context("Workspace owner was not retained")?
        .finish()?;
    ensure!(owners.next().is_none(), "unexpected ordinary owner");
    remaining_owner_time(deadline)?;
    Ok(OwnedPairOutput { main, workspace })
}

#[cfg(test)]
mod tests {
    mod committed_scope_trace {
        include!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/support/committed_scope_trace.rs"
        ));
    }

    use super::*;

    #[test]
    fn owned_lanes_share_process_observer_lock_across_isolated_temp_roots() {
        use std::ffi::OsStr;
        let root = tempfile::tempdir().unwrap();
        let capture = root.path().join("owner-capture");
        let observe = |temp: &str| {
            let mut command = Command::new("/proc/self/exe");
            command.env("TMPDIR", root.path().join(temp));
            bind_pair_process_observer_lock(&mut command, &capture);
            let environment = command
                .get_envs()
                .map(|(key, value)| (key.to_owned(), value.map(OsStr::to_owned)))
                .collect::<std::collections::BTreeMap<_, _>>();
            (
                environment[OsStr::new("TMPDIR")].clone().unwrap(),
                environment[OsStr::new("AI_COCKPIT_PROCESS_OBSERVER_LOCK")]
                    .clone()
                    .unwrap(),
            )
        };
        let (main_temp, main_lock) = observe("main");
        let (workspace_temp, workspace_lock) = observe("workspace");
        assert_ne!(main_temp, workspace_temp);
        assert_eq!(main_lock, workspace_lock);
        assert_eq!(
            Path::new(&main_lock),
            capture.join("ordinary-pair-process-observer.lock")
        );
    }

    #[test]
    fn owner_diagnostic_never_surfaces_arbitrary_worker_text() {
        assert_eq!(
            OwnerFailureStage::from_marker("COCKPIT_ORDINARY_OWNER_STAGE:workspace_lease"),
            Some("workspace_lease")
        );
        assert_eq!(
            OwnerFailureStage::from_marker("COCKPIT_ORDINARY_OWNER_STAGE:arbitrary text"),
            None
        );
        assert_eq!(
            OwnerFailureStage::from_marker("COCKPIT_ORDINARY_OWNER_STAGE:main_preflight sensitive"),
            None
        );
        assert_eq!(
            OwnerFailureStage::from_marker("prefix COCKPIT_ORDINARY_OWNER_STAGE:main_preflight"),
            None
        );
    }

    #[test]
    #[ignore = "owned Workspace diagnostic child fixture only"]
    fn owned_workspace_diagnostic_fixture_child() {
        use std::io::Write;
        if std::env::var_os("COCKPIT_OWNED_DIAGNOSTIC_FIXTURE").is_none() {
            return;
        }
        let child = Command::new("/bin/sh")
            .args([
                "-c",
                "printf '%s\n' '(os error 11): raw untrusted stderr' >&2; exit 101",
            ])
            .output()
            .unwrap();
        let code = child.status.code().unwrap();
        assert_eq!(code, 101);
        let captured = std::str::from_utf8(&child.stderr).unwrap();
        assert!(captured.contains("(os error 11)"));
        let case = "cross_wi_candidate_preflight_runs_registered_conformance_with_current_runtime";
        let stdout = format!(
            "running 1 test\ntest {case} ... FAILED\n\nfailures:\n\n---- {case} stdout ----\n\nfailures:\n    {case}\n\ntest result: FAILED. 0 passed; 1 failed; finished in 1.23s"
        );
        let diagnostic =
            if std::env::var("COCKPIT_OWNED_DIAGNOSTIC_FIXTURE").as_deref() == Ok("example") {
                "example-reuse/first-composition-command+command_timed_out"
            } else {
                "os-11"
            };
        let stderr = format!(
            "Running fixture\nCOCKPIT_CASE_STEP:cross_wi:cargo_probe:in:0\nCOCKPIT_CASE_STEP:cross_wi:cargo_probe:out:1230\nCOCKPIT_CASE_STEP:cross_wi:cargo_status:in:0\nCOCKPIT_CROSS_WI_CARGO_FAILURE:exit:{code}:run:{diagnostic}\n{captured}"
        );
        let red = OwnedWorkspaceFailure::Group {
            id: "cockpit-cli/test/cross_wi_candidate_preflight".into(),
            timed_out: false,
            reason: crate::workspace_package_runner::GroupFailureReason::CommandFailed,
            exit_code: Some(101),
            signal: None,
            test_observation: Some(Box::new(
                crate::workspace_package_runner::progress::failure_observation(&stdout, &stderr),
            )),
        };
        writeln!(std::io::stderr(), "raw untrusted stderr must not escape").unwrap();
        let scope_case = "committed_scope_is_enforced_by_preflight_verification_and_pr_gate";
        let scope_stdout = format!(
            "running 1 test\ntest {scope_case} ... FAILED\n\nfailures:\n\n---- {scope_case} stdout ----\n\nfailures:\n    {scope_case}\n\ntest result: FAILED. 0 passed; 1 failed; finished in 1.23s"
        );
        let mut scope_stderr = b"COCKPIT_CASE_STEP:committed_scope:mcp_owned:in:0\nCOCKPIT_CASE_STEP:committed_scope:verify_fresh:in:0\nCOCKPIT_CASE_STEP:committed_scope:decode:in:0\nCOCKPIT_CASE_STEP:committed_scope:decode:out:2\nCOCKPIT_CASE_STEP:committed_scope:verify_status:in:0\n".to_vec();
        committed_scope_trace::write_verify_mismatch(
            &mut scope_stderr,
            "mcp_owned",
            "verify_fresh",
            &child,
            &json!({"gate":"verification_preconditions","diagnostic":"raw untrusted stderr"}),
        );
        scope_stderr.extend_from_slice(captured.as_bytes());
        let scope = OwnedWorkspaceFailure::Group {
            id: "cockpit-cli/test/committed_scope_admission".into(),
            timed_out: false,
            reason: crate::workspace_package_runner::GroupFailureReason::CommandFailed,
            exit_code: Some(101),
            signal: None,
            test_observation: Some(Box::new(
                crate::workspace_package_runner::progress::failure_observation(
                    &scope_stdout,
                    std::str::from_utf8(&scope_stderr).unwrap(),
                ),
            )),
        };
        let scope_only =
            std::env::var("COCKPIT_OWNED_DIAGNOSTIC_FIXTURE").as_deref() == Ok("scope");
        let another = OwnedWorkspaceFailure::Group {
            id: "cockpit-cli/test/second_fixture".into(),
            timed_out: false,
            reason: crate::workspace_package_runner::GroupFailureReason::CommandFailed,
            exit_code: Some(102),
            signal: None,
            test_observation: None,
        };
        let (red, groups) = if scope_only {
            (scope.clone(), vec![scope])
        } else if std::env::var("COCKPIT_OWNED_DIAGNOSTIC_FIXTURE").as_deref() == Ok("history") {
            let case = "historical_and_route_parity::historical_applicability_shared_malformed_config_and_partial_corrupt_history_fail_in_both_local_runners";
            let output = format!(
                "running 1 test\ntest {case} ... FAILED\n\nfailures:\n\n---- {case} stdout ----\n\nfailures:\n    {case}\n\ntest result: FAILED. 0 passed; 1 failed; finished in 1.23s"
            );
            let trace = "COCKPIT_CASE_STEP:history_parity:partial-archive/diagnosticDigest:in:0\nraw untrusted stderr";
            let history = OwnedWorkspaceFailure::Group {
                id: "cockpit-cli/test/native_local_gate_dispatch".into(),
                timed_out: false,
                reason: crate::workspace_package_runner::GroupFailureReason::CommandFailed,
                exit_code: Some(code),
                signal: None,
                test_observation: Some(Box::new(
                    crate::workspace_package_runner::progress::failure_observation(&output, trace),
                )),
            };
            (history.clone(), vec![history])
        } else {
            (red.clone(), vec![red, another])
        };
        let batch = OwnedWorkspaceFailures {
            groups,
            truncated: false,
        };
        writeln!(std::io::stderr(), "{}", batch.line().unwrap()).unwrap();
        writeln!(std::io::stderr(), "{}", red.line().unwrap()).unwrap();
        writeln!(
            std::io::stderr(),
            "{}workspace_execution",
            OwnerFailureStage::MARKER
        )
        .unwrap();
        std::process::exit(1);
    }

    #[test]
    fn failed_main_child_preserves_exact_failure_after_gate_stdout() {
        let Some(_owner) = session::enter_test_owner(
            module_path!(),
            "failed_main_child_preserves_exact_failure_after_gate_stdout",
        ) else {
            return;
        };
        let fixture = tempfile::tempdir().unwrap();
        let stdout = tempfile::tempfile_in(fixture.path()).unwrap();
        let stderr = tempfile::tempfile_in(fixture.path()).unwrap();
        let child = Command::new("sh")
            .args(["-c", r#"printf '%s\n' 'raw private fixture text' 'COCKPIT_OWNED_MAIN_TERMINAL:{"schemaVersion":1,"nonce":"exact","challengeDigest":"digest","phase":{"complete":false,"gates":[{"id":"gate_a","state":"failed","failureCode":"quality_gate_failed:gate_a","detail":"secret fixture text"}]}}'; printf '%s\n' 'raw stderr' 'COCKPIT_ORDINARY_OWNER_STAGE:main_execution' >&2; exit 1"#])
            .stdout(Stdio::from(stdout.try_clone().unwrap()))
            .stderr(Stdio::from(stderr.try_clone().unwrap()))
            .spawn()
            .unwrap();
        let owner = OwnerProcess {
            lane: OwnedOrdinaryLane::Main,
            child,
            stdout,
            stderr,
            terminal: None,
        };
        let binding = ProgressBinding {
            main_nonce: "exact",
            main_challenge_digest: "digest",
            workspace_nonce: "unused",
            main_gates: &["gate_early", "gate_a"],
        };
        let error = observe_pair_with_progress(
            vec![owner],
            Instant::now() + Duration::from_secs(3),
            Some(binding),
        )
        .err()
        .expect("Main child fails");
        let detail = error
            .downcast_ref::<MainFailureDiagnostic>()
            .expect("typed Main diagnostic");
        assert_eq!(
            detail.0.as_ref().unwrap(),
            &json!({"gateId":"gate_a","failureCode":"quality_gate_failed"})
        );
    }

    #[test]
    fn failed_real_owned_child_exports_only_incomplete_typed_group_diagnostic() {
        let Some(_owner) = session::enter_test_owner(
            module_path!(),
            "failed_real_owned_child_exports_only_incomplete_typed_group_diagnostic",
        ) else {
            return;
        };
        let fixture = tempfile::tempdir().unwrap();
        let repository = fixture.path().canonicalize().unwrap();
        let observe_failed_child = |mode, group| {
            let stdout = tempfile::tempfile_in(&repository).unwrap();
            let stderr = tempfile::tempfile_in(&repository).unwrap();
            let child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "local_repository_gates::hosted::ordinary_owner::tests::owned_workspace_diagnostic_fixture_child", "--ignored", "--nocapture"])
            .env("COCKPIT_OWNED_DIAGNOSTIC_FIXTURE", mode)
            .stdout(Stdio::from(stdout.try_clone().unwrap()))
            .stderr(Stdio::from(stderr.try_clone().unwrap()))
            .spawn()
            .unwrap();
            let result = observe_pair(
                vec![OwnerProcess {
                    lane: OwnedOrdinaryLane::Workspace,
                    child,
                    stdout,
                    stderr,
                    terminal: None,
                }],
                Instant::now() + Duration::from_secs(3),
            );
            let error = result.err().expect("real child deliberately failed");
            let message = format!("{error:#}");
            assert!(message.contains(group));
            assert!(!message.contains("raw untrusted stderr"));
            error
        };
        let error = observe_failed_child("1", "cockpit-cli/test/cross_wi_candidate_preflight");
        let detail = error.downcast_ref::<WorkspaceFailureDiagnostic>().unwrap();
        let revision = "1".repeat(40);
        let read = |detail| {
            super::super::ordinary_parent::write_workspace_failure_diagnostic(
                &repository,
                &revision,
                detail,
            )
            .unwrap();
            let bytes = fs::read(
                repository
                    .join("target/repository-gate-diagnostics/ordinary-workspace-failure.log"),
            )
            .unwrap();
            assert!(bytes.len() < 2048);
            assert!(!String::from_utf8_lossy(&bytes).contains("raw untrusted stderr"));
            assert!(
                !repository
                    .join("target/workspace-package-coverage.json")
                    .exists()
            );
            serde_json::from_slice::<Value>(&bytes).unwrap()
        };
        let exported = read(detail);
        assert_eq!(exported["complete"], false);
        assert_eq!(exported["testedRevision"], revision);
        assert_eq!(
            exported["failure"]["id"],
            "cockpit-cli/test/cross_wi_candidate_preflight"
        );
        assert_eq!(exported["failure"]["timed_out"], false);
        assert_eq!(exported["failure"]["reason"], "command_failed");
        assert_eq!(exported["failure"]["exit_code"], 101);
        assert_eq!(exported["failedGroups"].as_array().unwrap().len(), 2);
        assert_eq!(
            exported["failedGroups"][1]["id"],
            "cockpit-cli/test/second_fixture"
        );
        assert_eq!(exported["failedGroups"][1]["exit_code"], 102);
        assert_eq!(exported["failedGroupsTruncated"], false);
        assert_eq!(
            exported["failure"]["test_observation"]["reportedFailedCase"],
            "cross_wi_candidate_preflight_runs_registered_conformance_with_current_runtime"
        );
        let case = &exported["failure"]["test_observation"]["caseStep"];
        assert_eq!(case["pending"], "cargo_status");
        assert_eq!(case["lastCompleted"], json!(["cargo_probe", 1230]));
        assert_eq!(
            case["innerCargoFailure"],
            json!({"termination":"exit","value":101,"stage":"run","detail":"os-11"})
        );
        let example =
            observe_failed_child("example", "cockpit-cli/test/cross_wi_candidate_preflight");
        let example_export = read(
            example
                .downcast_ref::<WorkspaceFailureDiagnostic>()
                .unwrap(),
        );
        assert_eq!(
            example_export["failure"]["test_observation"]["caseStep"]["innerCargoFailure"],
            json!({"termination":"exit","value":101,"stage":"run","detail":"example-reuse/first-composition-command+command_timed_out"})
        );
        let scope_error =
            observe_failed_child("scope", "cockpit-cli/test/committed_scope_admission");
        let exported_scope = read(
            scope_error
                .downcast_ref::<WorkspaceFailureDiagnostic>()
                .unwrap(),
        );
        assert_eq!(exported_scope["failure"]["exit_code"], 101);
        assert_eq!(exported_scope["complete"], false);
        let scope = &exported_scope["failure"]["test_observation"]["caseStep"];
        assert_eq!(scope["pending"], "verify_status");
        assert_eq!(scope["lastCompleted"], json!(["decode", 2]));
        assert_eq!(
            scope["committedScopeStatus"],
            json!({
                "branch":"mcp_owned","operation":"verify_fresh",
                "termination":"exit","value":101,"outcome":"preconditions"
            })
        );
        let history =
            observe_failed_child("history", "cockpit-cli/test/native_local_gate_dispatch");
        let exported_history = read(
            history
                .downcast_ref::<WorkspaceFailureDiagnostic>()
                .unwrap(),
        );
        assert_eq!(
            exported_history["failure"]["test_observation"]["caseStep"]["pending"],
            "partial-archive/diagnosticDigest"
        );
        let missing = read(&WorkspaceFailureDiagnostic(None, None));
        assert_eq!(missing["state"], "evidence_unavailable");
        assert!(missing["failure"].is_null());
    }

    #[test]
    fn only_fixed_control_owner_can_carry_existing_host_budget() {
        assert!(remaining_owner_time(Instant::now() + Duration::from_secs(1100)).is_ok());
        let margin = Duration::from_secs(1);
        assert!(remaining_owner_time(Instant::now() + MAX_OWNER_LIFETIME - margin).is_ok());
        assert!(remaining_owner_time(Instant::now() + MAX_OWNER_LIFETIME + margin).is_err());
        assert!(cockpit_verification::validate_timeout_seconds(900, "registered gate").is_ok());
        assert!(cockpit_verification::validate_timeout_seconds(901, "registered gate").is_err());
    }

    #[test]
    fn exact_pair_handles_cancel_at_original_short_cutoff() {
        let Some(_owner) = session::enter_test_owner(
            module_path!(),
            "exact_pair_handles_cancel_at_original_short_cutoff",
        ) else {
            return;
        };
        let fixture = tempfile::tempdir().unwrap();
        let launch = |program: &str, args: &[&str]| {
            let stdout = tempfile::tempfile_in(fixture.path()).unwrap();
            let stderr = tempfile::tempfile_in(fixture.path()).unwrap();
            let child = Command::new(program)
                .args(args)
                .stdout(Stdio::from(stdout.try_clone().unwrap()))
                .stderr(Stdio::from(stderr.try_clone().unwrap()))
                .stdin(Stdio::null())
                .spawn()
                .unwrap();
            let pid = child.id();
            (
                pid,
                OwnerProcess {
                    lane: OwnedOrdinaryLane::Main,
                    child,
                    stdout,
                    stderr,
                    terminal: None,
                },
            )
        };
        let (_, main) = launch("/bin/echo", &["main"]);
        let (_, workspace) = launch("/bin/echo", &["workspace"]);
        let done = observe_pair(
            vec![main, workspace],
            Instant::now() + Duration::from_secs(2),
        )
        .unwrap();
        assert_eq!(done.main, b"main\n");
        assert_eq!(done.workspace, b"workspace\n");
        let (main_pid, main) = launch("/bin/sleep", &["3"]);
        let (workspace_pid, workspace) = launch("/bin/echo", &["workspace"]);
        use std::io::Write;
        let mut main = main;
        let mut workspace = workspace;
        workspace.lane = OwnedOrdinaryLane::Workspace;
        main.stderr.write_all(&[b'x'; 32 * 1024]).unwrap();
        writeln!(
            main.stderr,
            "\nordinary fixture text\nCOCKPIT_ORDINARY_PROGRESS:main-nonce:gate_early:start:320\nCOCKPIT_ORDINARY_PROGRESS:main-nonce:gate_early:end:35\nCOCKPIT_ORDINARY_PROGRESS:main-nonce:gate_a:start:100"
        )
        .unwrap();
        writeln!(
            workspace.stderr,
            "COCKPIT_ORDINARY_PROGRESS:main-nonce:workspace_package_tests:start:100"
        )
        .unwrap();
        let deadline = Instant::now() + Duration::from_millis(150);
        let error = observe_pair_with_progress(
            vec![main, workspace],
            deadline,
            Some(ProgressBinding {
                main_nonce: "main-nonce",
                main_challenge_digest: "main-challenge-digest",
                workspace_nonce: "workspace-nonce",
                main_gates: &["gate_early", "gate_a"],
            }),
        )
        .err()
        .expect("short cutoff cannot return terminal success");
        let diagnostic = error.downcast_ref::<CutoffProgress>().unwrap();
        assert_eq!(diagnostic.0[0]["ownerObservation"], "active_before_cleanup");
        assert_eq!(diagnostic.0[0]["lastInvocation"]["gateId"], "gate_a");
        assert!(diagnostic.0[0]["lastInvocation"]["endedElapsedMs"].is_null());
        assert_eq!(diagnostic.0[0]["lastInvocation"]["remainingMsAtStart"], 100);
        assert_eq!(
            diagnostic.0[0]["observedInvocations"][0]["endedElapsedMs"],
            35
        );
        assert!(diagnostic.0[1]["lastInvocation"].is_null());
        assert!(!diagnostic.0.to_string().contains("ordinary fixture text"));
        assert!(diagnostic.0.to_string().len() < 1024);
        let repository = fixture.path().canonicalize().unwrap();
        let revision = "1".repeat(40);
        let route_digest = format!("sha256:{}", "2".repeat(64));
        let exported = super::ordinary_parent::write_cutoff_progress_diagnostic(
            &repository,
            &revision,
            &route_digest,
            diagnostic,
        )
        .unwrap();
        let report: Value = serde_json::from_slice(&fs::read(exported).unwrap()).unwrap();
        assert_eq!(report["complete"], false);
        assert_eq!(report["coverageClaimed"], false);
        assert_eq!(report["testedRevision"], revision);
        assert_eq!(report["routeDigest"], route_digest);
        assert!(!repository.join("target/repository-gates.json").exists());
        assert!(!Path::new(&format!("/proc/{main_pid}")).exists());
        assert!(!Path::new(&format!("/proc/{workspace_pid}")).exists());
    }
}
