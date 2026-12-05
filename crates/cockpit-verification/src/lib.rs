pub mod action_runtime_policy;
pub mod benchmark_stats;
pub mod composition;
mod composition_outcome_rule;
pub mod development_cycle_cost;
pub mod documentation_budget;
pub mod documentation_reader;
pub mod gate_plan;
pub mod historical_parity;
pub mod incremental_impact;
pub mod onboarding;
pub mod parity_inputs;
pub mod promotion_projection;
pub mod promotion_receipt;
pub mod reference_examples;
pub mod resource_finalization_documents;
pub mod runtime_benchmark_scenarios;

pub use composition::{
    CompositionAttempt, CompositionCleanupDisposition, CompositionCommand, CompositionError,
    CompositionExecutionOutcome, CompositionExecutionRecord, CompositionIdentity, CompositionInput,
    CompositionParentCatalog, CompositionParentCleanup, CompositionParentEvent,
    CompositionParentIdentity, CompositionParentObservation, CompositionParentObservationFacts,
    CompositionParentView, CompositionPrecondition, CompositionProcessIdentity,
    CompositionSupervisorBackend, CompositionSupervisorControl, CompositionSupervisorLaunch,
    CompositionSupervisorReady, CompositionSupervisorReceipt, CompositionSupervisorReply,
    OwnerInterruptionGuard, ReuseDecision, ReuseDecisionKind, classify_reuse,
    composition_attempt_record_name_matches, composition_commands_digest,
    composition_linux_boot_id, current_composition_process_identity, execution_records_digest,
    initialize_composition_supervisor_backend, new_composition_run_nonce,
    new_supervised_composition_attempt_id, observe_composition_process_identity,
    reap_composition_supervisor_descendants, record_composition_supervisor_failure,
    run_composition, run_composition_with_process_gates, run_composition_with_supervisor_receipt,
    run_composition_with_supervisor_receipt_and_parent_catalog,
};

#[cfg(all(feature = "test-support", target_os = "linux"))]
#[doc(hidden)]
pub use composition::{
    TestCompletedWorktreeObservation, run_composition_with_test_completed_worktree_observation,
};

use cockpit_core::Digest;
use cockpit_evidence::{
    EvidenceContext, ReusableReceipt, ReuseAction, ReuseReason, ReuseState, decide_reuse,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest as Sha2Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs::{File, OpenOptions};
#[cfg(any(test, not(unix)))]
use std::io::BufReader;
use std::io::{BufRead, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use thiserror::Error;

pub const MAX_CAPTURE_BYTES_PER_STREAM: usize = 64 * 1024;
pub const MAX_TASK_OUTPUT_CAPTURE_BYTES: u64 = 256 * 1024 * 1024;
pub const REUSABLE_RECEIPT_TTL_SECONDS: i64 = 24 * 60 * 60;
pub const DEFAULT_EXECUTION_SECONDS: u64 = cockpit_protocol::DEFAULT_VERIFICATION_TIMEOUT_SECONDS;
pub const MAX_ALLOWED_EXECUTION_SECONDS: u64 = cockpit_protocol::MAX_VERIFICATION_TIMEOUT_SECONDS;
pub const MAX_EXECUTION_SECONDS: u64 = DEFAULT_EXECUTION_SECONDS;
const MAX_SUPERVISOR_REQUEST_BYTES: usize = 1024 * 1024;
const MAX_SUPERVISOR_RESPONSE_BYTES: usize = 1024 * 1024;
const SUPERVISOR_STARTUP_DEADLINE: Duration = Duration::from_secs(10);
const SUPERVISOR_CLEANUP_GRACE: Duration = Duration::from_secs(10);
const SUPERVISOR_PROTOCOL_CLOSE_GRACE: Duration = Duration::from_secs(2);
const SUPERVISOR_PARENT_CLEANUP_GRACE: Duration = Duration::from_secs(
    SUPERVISOR_CLEANUP_GRACE.as_secs() + SUPERVISOR_PROTOCOL_CLOSE_GRACE.as_secs(),
);
const MAX_CLEANUP_REMAINING_PIDS: usize = 128;
const MAX_CLEANUP_DIAGNOSTIC_BYTES: usize = 4096;
#[cfg(target_os = "macos")]
const RETAINED_OWNER_DEADLINE: Duration = Duration::from_secs(30);

#[cfg(unix)]
#[doc(hidden)]
pub mod supervisor_pipe {
    use std::collections::VecDeque;
    use std::io::{self, Read, Write};
    use std::os::fd::AsRawFd;
    use std::process::Child;
    use std::time::Instant;

    fn nonblocking(stream: &impl AsRawFd) -> io::Result<()> {
        let fd = stream.as_raw_fd();
        let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
        if flags < 0 {
            return Err(io::Error::last_os_error());
        }
        if unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    fn poll_until(stream: &impl AsRawFd, events: i16, deadline: Instant) -> io::Result<()> {
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "supervisor pipe deadline",
                ));
            }
            let mut fd = libc::pollfd {
                fd: stream.as_raw_fd(),
                events,
                revents: 0,
            };
            let ready = unsafe {
                libc::poll(
                    &mut fd,
                    1,
                    remaining.as_millis().clamp(1, 10) as libc::c_int,
                )
            };
            if ready < 0 {
                let error = io::Error::last_os_error();
                if error.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(error);
            }
            if fd.revents & (libc::POLLERR | libc::POLLNVAL) != 0 {
                return Err(io::Error::new(
                    io::ErrorKind::BrokenPipe,
                    "supervisor pipe invalid",
                ));
            }
            if ready > 0 {
                return Ok(());
            }
        }
    }

    pub fn write_until<W: Write + AsRawFd>(
        stream: &mut W,
        bytes: &[u8],
        deadline: Instant,
    ) -> io::Result<()> {
        nonblocking(stream)?;
        let mut offset = 0;
        while offset < bytes.len() {
            if Instant::now() >= deadline {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "supervisor pipe write deadline",
                ));
            }
            let end = bytes.len().min(offset.saturating_add(8192));
            match stream.write(&bytes[offset..end]) {
                Ok(0) => {
                    return Err(io::Error::new(
                        io::ErrorKind::WriteZero,
                        "supervisor pipe made no progress",
                    ));
                }
                Ok(count) => offset += count,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    poll_until(stream, libc::POLLOUT, deadline)?;
                }
                Err(error) => return Err(error),
            }
        }
        if Instant::now() >= deadline {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "supervisor pipe write deadline",
            ));
        }
        Ok(())
    }

    pub struct FrameReader<R> {
        stream: R,
        pending: VecDeque<Vec<u8>>,
        frame: Vec<u8>,
        bytes: usize,
        total_limit: usize,
        frame_limit: usize,
        eof: bool,
        failure: Option<(io::ErrorKind, String)>,
    }

    impl<R: Read + AsRawFd> FrameReader<R> {
        pub fn new(stream: R, total_limit: usize, frame_limit: usize) -> io::Result<Self> {
            if total_limit == 0 || frame_limit == 0 || frame_limit > total_limit {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "invalid supervisor pipe byte limit",
                ));
            }
            nonblocking(&stream)?;
            Ok(Self {
                stream,
                pending: VecDeque::new(),
                frame: Vec::new(),
                bytes: 0,
                total_limit,
                frame_limit,
                eof: false,
                failure: None,
            })
        }

        fn fail(&mut self, kind: io::ErrorKind, reason: String) -> io::Result<()> {
            let (kind, reason) = self.failure.get_or_insert((kind, reason));
            self.pending.clear();
            Err(io::Error::new(*kind, reason.clone()))
        }

        pub fn set_frame_limit(&mut self, limit: usize) -> io::Result<()> {
            if limit == 0
                || limit > self.total_limit
                || self.frame.len() > limit
                || self.pending.iter().any(|frame| frame.len() > limit)
            {
                return self.fail(
                    io::ErrorKind::InvalidData,
                    "supervisor frame byte limit".into(),
                );
            }
            self.frame_limit = limit;
            Ok(())
        }

        pub fn pump(&mut self) -> io::Result<()> {
            if let Some((kind, reason)) = &self.failure {
                return Err(io::Error::new(*kind, reason.clone()));
            }
            if self.eof {
                return Ok(());
            }
            let mut buffer = [0_u8; 8192];
            for _ in 0..2 {
                let count = match self.stream.read(&mut buffer) {
                    Ok(0) => {
                        self.eof = true;
                        if !self.frame.is_empty() {
                            return self.fail(
                                io::ErrorKind::InvalidData,
                                "unterminated supervisor frame".into(),
                            );
                        }
                        return Ok(());
                    }
                    Ok(count) => count,
                    Err(error)
                        if matches!(
                            error.kind(),
                            io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                        ) =>
                    {
                        return Ok(());
                    }
                    Err(error) => {
                        return self.fail(error.kind(), format!("read supervisor pipe: {error}"));
                    }
                };
                self.bytes = self.bytes.saturating_add(count);
                if self.bytes > self.total_limit {
                    return self.fail(
                        io::ErrorKind::InvalidData,
                        "supervisor aggregate byte limit".into(),
                    );
                }
                for byte in &buffer[..count] {
                    if *byte == b'\n' {
                        self.pending.push_back(std::mem::take(&mut self.frame));
                    } else {
                        self.frame.push(*byte);
                        if self.frame.len() > self.frame_limit {
                            return self.fail(
                                io::ErrorKind::InvalidData,
                                "supervisor frame byte limit".into(),
                            );
                        }
                    }
                }
            }
            Ok(())
        }

        pub fn pop_frame(&mut self) -> Option<Vec<u8>> {
            self.pending.pop_front()
        }
        pub fn eof(&self) -> bool {
            self.eof
        }
        pub fn has_buffered_bytes(&self) -> bool {
            !self.frame.is_empty() || !self.pending.is_empty()
        }
        pub fn wait_readable_until(&self, deadline: Instant) -> io::Result<()> {
            poll_until(&self.stream, libc::POLLIN | libc::POLLHUP, deadline)
        }
        pub fn receive_until(&mut self, deadline: Instant) -> io::Result<Option<Vec<u8>>> {
            loop {
                if Instant::now() >= deadline {
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "supervisor pipe read deadline",
                    ));
                }
                self.pump()?;
                if let Some(frame) = self.pop_frame() {
                    return Ok(Some(frame));
                }
                if self.eof {
                    return Ok(None);
                }
                self.wait_readable_until(deadline)?;
            }
        }
    }

    pub fn observe_owned_child_exit(child: &Child) -> io::Result<bool> {
        if !(2..=i32::MAX as u32).contains(&child.id()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid owned child PID",
            ));
        }
        let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
        let result = unsafe {
            libc::waitid(
                libc::P_PID,
                child.id() as libc::id_t,
                &mut info,
                libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
            )
        };
        if result < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(unsafe { info.si_pid() } == child.id() as libc::pid_t)
    }
}

#[cfg(target_os = "macos")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct MacOwnedChildIdentity {
    pid: u32,
    started_seconds: u64,
    started_microseconds: u64,
}

#[cfg(target_os = "macos")]
thread_local! {
    static MAC_SPAWN_IDENTITIES: std::cell::RefCell<std::collections::HashMap<u32, Option<MacOwnedChildIdentity>>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

#[cfg(target_os = "macos")]
fn mac_process_identity(pid: u32) -> std::io::Result<MacOwnedChildIdentity> {
    if !(2..=i32::MAX as u32).contains(&pid) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "invalid child PID",
        ));
    }
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
    let read = unsafe {
        libc::proc_pidinfo(
            pid as libc::c_int,
            libc::PROC_PIDTBSDINFO,
            0,
            (&mut info as *mut libc::proc_bsdinfo).cast(),
            size,
        )
    };
    if read != size || info.pbi_pid != pid || info.pbi_start_tvsec == 0 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "owned child birth identity is unavailable",
        ));
    }
    Ok(MacOwnedChildIdentity {
        pid,
        started_seconds: info.pbi_start_tvsec,
        started_microseconds: info.pbi_start_tvusec,
    })
}

#[cfg(target_os = "macos")]
fn mac_register_spawned_child(child: &Child) {
    let pid = child.id();
    let identity = mac_process_identity(pid).ok();
    MAC_SPAWN_IDENTITIES.with(|recorded| {
        let mut recorded = recorded.borrow_mut();
        if let std::collections::hash_map::Entry::Vacant(entry) = recorded.entry(pid) {
            entry.insert(identity);
        } else {
            recorded.insert(pid, None);
        }
    });
}

#[cfg(target_os = "macos")]
fn mac_expected_child_identity(pid: u32) -> std::io::Result<MacOwnedChildIdentity> {
    MAC_SPAWN_IDENTITIES
        .with(|recorded| recorded.borrow().get(&pid).copied().flatten())
        .ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "child identity is not uniquely registered",
            )
        })
}

#[cfg(target_os = "macos")]
fn mac_observe_owned_child_identity(child: &Child) -> std::io::Result<MacOwnedChildIdentity> {
    supervisor_pipe::observe_owned_child_exit(child)?;
    mac_process_identity(child.id())
}

#[cfg(target_os = "macos")]
fn mac_reject_known_identity_change(child: &Child) -> std::io::Result<()> {
    let expected = mac_expected_child_identity(child.id());
    let observed = mac_process_identity(child.id());
    match (expected, observed) {
        (Ok(expected), Ok(observed)) if expected != observed => Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "owned child identity changed",
        )),
        (Err(_), Ok(_)) => Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "spawned child identity was not recorded",
        )),
        _ => Ok(()),
    }
}

#[cfg(target_os = "macos")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MacGroupSignalResult {
    IdentityUnconfirmed,
    Attempted { returned: i32, errno: Option<i32> },
}

#[cfg(target_os = "macos")]
impl MacGroupSignalResult {
    fn attempted(self) -> bool {
        matches!(self, Self::Attempted { .. })
    }

    fn diagnostic(self) -> String {
        match self {
            Self::IdentityUnconfirmed => "not_attempted_identity_unconfirmed".into(),
            Self::Attempted { returned, errno } => {
                format!("attempted=true return={returned} errno={errno:?}")
            }
        }
    }
}

#[cfg(target_os = "macos")]
fn mac_signal_if_same_identity(
    expected: MacOwnedChildIdentity,
    mut observe: impl FnMut() -> std::io::Result<MacOwnedChildIdentity>,
    mut signal: impl FnMut(u32) -> (i32, Option<i32>),
) -> MacGroupSignalResult {
    if observe().ok() != Some(expected) || observe().ok() != Some(expected) {
        return MacGroupSignalResult::IdentityUnconfirmed;
    }
    let (returned, errno) = signal(expected.pid);
    MacGroupSignalResult::Attempted { returned, errno }
}

#[cfg(target_os = "macos")]
fn mac_signal_registered_group_with(
    child_id: u32,
    observe: impl FnMut() -> std::io::Result<MacOwnedChildIdentity>,
    signal: impl FnMut(u32) -> (i32, Option<i32>),
) -> MacGroupSignalResult {
    let Ok(expected) = mac_expected_child_identity(child_id) else {
        return MacGroupSignalResult::IdentityUnconfirmed;
    };
    mac_signal_if_same_identity(expected, observe, signal)
}

#[cfg(target_os = "macos")]
fn mac_signal_owned_group(child: &Child, child_id: u32) -> MacGroupSignalResult {
    mac_signal_owned_group_with(child, child_id, |pid| {
        let returned = unsafe { libc::kill(-(pid as libc::pid_t), libc::SIGKILL) };
        let errno = (returned == -1)
            .then(|| std::io::Error::last_os_error().raw_os_error())
            .flatten();
        (returned, errno)
    })
}

#[cfg(target_os = "macos")]
fn mac_signal_owned_group_with(
    child: &Child,
    child_id: u32,
    signal: impl FnMut(u32) -> (i32, Option<i32>),
) -> MacGroupSignalResult {
    if child.id() != child_id {
        return MacGroupSignalResult::IdentityUnconfirmed;
    }
    mac_signal_registered_group_with(child_id, || mac_observe_owned_child_identity(child), signal)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PerformanceSample {
    pub name: String,
    pub elapsed_ms: u128,
    pub iterations: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PerformanceBudget {
    pub name: String,
    pub max_elapsed_ms: u128,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PerformanceBaseline {
    pub schema_version: u32,
    pub runtime_version: String,
    pub runtime_digest: String,
    pub repository_id: String,
    pub captured_at: String,
    pub samples: Vec<PerformanceSample>,
    pub budgets: Vec<PerformanceBudget>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PerformanceAssessment {
    pub state: String,
    pub measured: usize,
    pub passed: usize,
    pub failures: Vec<String>,
}

impl PerformanceBaseline {
    pub fn assess(&self) -> PerformanceAssessment {
        let mut failures = Vec::new();
        if self.schema_version != 1 {
            failures.push("unsupported_baseline_schema".into());
        }
        if self.runtime_version.trim().is_empty()
            || !valid_hex_digest(&self.runtime_digest)
            || !valid_hex_digest(&self.repository_id)
            || self.captured_at.trim().is_empty()
        {
            failures.push("runtime_or_repository_identity_missing".into());
        }
        let mut sample_names = BTreeSet::new();
        for sample in &self.samples {
            if !sample_names.insert(sample.name.as_str()) {
                failures.push(format!("duplicate_sample:{}", sample.name));
            }
        }
        let mut budget_names = BTreeSet::new();
        for budget in &self.budgets {
            if !budget_names.insert(budget.name.as_str()) {
                failures.push(format!("duplicate_budget:{}", budget.name));
            }
        }
        let mut measured = 0;
        let mut passed = 0;
        for budget in &self.budgets {
            let Some(sample) = self
                .samples
                .iter()
                .find(|sample| sample.name == budget.name)
            else {
                failures.push(format!("sample_missing:{}", budget.name));
                continue;
            };
            measured += 1;
            if sample.iterations == 0 {
                failures.push(format!("iterations_zero:{}", budget.name));
            } else if sample.elapsed_ms <= budget.max_elapsed_ms {
                passed += 1;
            } else {
                failures.push(format!(
                    "budget_exceeded:{}:{}>{}",
                    budget.name, sample.elapsed_ms, budget.max_elapsed_ms
                ));
            }
        }
        let state = if failures.is_empty() && measured == self.budgets.len() {
            "passed"
        } else {
            "failed"
        };
        PerformanceAssessment {
            state: state.into(),
            measured,
            passed,
            failures,
        }
    }
}

fn valid_hex_digest(value: &str) -> bool {
    let Some(hex) = value.strip_prefix("sha256:") else {
        return false;
    };
    hex.len() == 64 && hex.bytes().all(|byte| byte.is_ascii_hexdigit())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VerificationNodeKind {
    Protected,
    Reusable,
    External,
    ProjectCommand,
    Governance,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerificationNode {
    pub id: String,
    pub kind: VerificationNodeKind,
    pub dependencies: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerificationPlan {
    pub node_ids: Vec<String>,
    pub max_workers: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PolicyPlannerInput {
    pub operation: String,
    pub stage: String,
    pub protected_gate: Option<String>,
    pub policies: Vec<cockpit_protocol::GovernancePolicy>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PolicyVerificationPlan {
    pub schema_version: u32,
    pub operation: String,
    pub stage: String,
    pub requirement: cockpit_protocol::VerificationRequirement,
    pub source_policy_ids: Vec<String>,
    pub escalation_reasons: Vec<String>,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum PolicyPlannerError {
    #[error("policy planner requires at least one ordered policy layer")]
    NoPolicies,
    #[error("policy layer {0} has an empty policy id")]
    EmptyPolicyId(String),
    #[error("policy layer {0} is missing a rule for operation {1}")]
    OperationRuleMissing(String, String),
    #[error("policy {0} has no verification requirement for operation {1}")]
    VerificationRequirementMissing(String, String),
    #[error("policy {0} verification requirement is not traceable to its policy id")]
    PolicyReferenceMissing(String),
    #[error("policy {0} verification requirement does not reference stage {1}")]
    StageReferenceMissing(String, String),
    #[error("policy {0} verification requirement does not reference protected gate {1}")]
    GateReferenceMissing(String, String),
    #[error("invalid verification requirement in policy {0}: {1}")]
    InvalidRequirement(String, String),
    #[error("policy merge failed: {0}")]
    PolicyMerge(String),
}

pub const POLICY_PLANNER_SCHEMA_VERSION: u32 = 1;

pub fn plan_policy_requirement(
    input: &PolicyPlannerInput,
) -> Result<PolicyVerificationPlan, PolicyPlannerError> {
    if input.policies.is_empty() {
        return Err(PolicyPlannerError::NoPolicies);
    }
    cockpit_protocol::VerificationStage::parse(&input.stage)
        .map_err(|error| PolicyPlannerError::InvalidRequirement("route".into(), error))?;
    let policy_refs = input.policies.iter().collect::<Vec<_>>();
    for policy in &input.policies {
        if policy.policy_id.trim().is_empty() {
            return Err(PolicyPlannerError::EmptyPolicyId(format!(
                "{:?}",
                policy.layer
            )));
        }
        let rule = policy
            .rules
            .iter()
            .find(|rule| rule.operation == input.operation)
            .ok_or_else(|| {
                PolicyPlannerError::OperationRuleMissing(
                    policy.policy_id.clone(),
                    input.operation.clone(),
                )
            })?;
        let requirement = rule.verification_requirement.as_ref().ok_or_else(|| {
            PolicyPlannerError::VerificationRequirementMissing(
                policy.policy_id.clone(),
                input.operation.clone(),
            )
        })?;
        requirement.validate().map_err(|error| {
            PolicyPlannerError::InvalidRequirement(policy.policy_id.clone(), error)
        })?;
        let policy_id_is_referenced = requirement.policy_refs.iter().any(|reference| {
            reference == &policy.policy_id
                || reference == &format!("policy:{}", policy.policy_id)
                || policy
                    .policy_id
                    .strip_prefix("effective:")
                    .is_some_and(|ids| ids.split(':').any(|id| reference == id))
        });
        if !policy_id_is_referenced {
            return Err(PolicyPlannerError::PolicyReferenceMissing(
                policy.policy_id.clone(),
            ));
        }
        if !requirement
            .stage_refs
            .iter()
            .any(|reference| reference == &input.stage)
        {
            return Err(PolicyPlannerError::StageReferenceMissing(
                policy.policy_id.clone(),
                input.stage.clone(),
            ));
        }
        if let Some(gate) = &input.protected_gate
            && !requirement
                .gate_refs
                .iter()
                .any(|reference| reference == gate)
        {
            return Err(PolicyPlannerError::GateReferenceMissing(
                policy.policy_id.clone(),
                gate.clone(),
            ));
        }
    }
    let effective = cockpit_protocol::merge_policy_layers(&policy_refs)
        .map_err(|error| PolicyPlannerError::PolicyMerge(error.to_string()))?;
    let requirement = effective
        .rules
        .iter()
        .find(|rule| rule.operation == input.operation)
        .and_then(|rule| rule.verification_requirement.clone())
        .ok_or_else(|| {
            PolicyPlannerError::VerificationRequirementMissing(
                effective.policy_id.clone(),
                input.operation.clone(),
            )
        })?;
    let escalation_reasons = input
        .policies
        .iter()
        .filter_map(|policy| {
            policy
                .rules
                .iter()
                .find(|rule| rule.operation == input.operation)
                .and_then(|rule| rule.verification_requirement.as_ref())
                .map(|requirement| format!("{}: {}", policy.policy_id, requirement.reason))
        })
        .collect();
    Ok(PolicyVerificationPlan {
        schema_version: POLICY_PLANNER_SCHEMA_VERSION,
        operation: input.operation.clone(),
        stage: input.stage.clone(),
        requirement,
        source_policy_ids: input
            .policies
            .iter()
            .map(|policy| policy.policy_id.clone())
            .collect(),
        escalation_reasons,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IntentScenarioRouteInput {
    pub intent: String,
    pub scenarios: Vec<String>,
    pub required_scenarios: Vec<String>,
    pub operation: String,
    pub stage: String,
    pub high_risk: bool,
    pub policy_plan: PolicyVerificationPlan,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct IntentScenarioRoute {
    pub schema_version: u32,
    pub operation: String,
    pub stage: String,
    pub intent_present: bool,
    pub scenario_ids: Vec<String>,
    pub high_risk: bool,
    pub requirement: cockpit_protocol::VerificationRequirement,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum IntentScenarioRouteError {
    #[error("contract intent is missing")]
    IntentMissing,
    #[error("required scenario is missing: {0}")]
    RequiredScenarioMissing(String),
    #[error("policy planner operation does not match route operation")]
    OperationMismatch,
    #[error("policy planner stage does not match route stage")]
    StageMismatch,
    #[error("policy requirement is not bound to route stage")]
    RequirementStageUnbound,
}

pub fn bind_intent_scenario_route(
    input: &IntentScenarioRouteInput,
) -> Result<IntentScenarioRoute, IntentScenarioRouteError> {
    if input.intent.trim().is_empty() {
        return Err(IntentScenarioRouteError::IntentMissing);
    }
    for required in &input.required_scenarios {
        if !input.scenarios.iter().any(|scenario| scenario == required) {
            return Err(IntentScenarioRouteError::RequiredScenarioMissing(
                required.clone(),
            ));
        }
    }
    if input.operation != input.policy_plan.operation {
        return Err(IntentScenarioRouteError::OperationMismatch);
    }
    if input.stage != input.policy_plan.stage {
        return Err(IntentScenarioRouteError::StageMismatch);
    }
    if !input
        .policy_plan
        .requirement
        .stage_refs
        .iter()
        .any(|stage| stage == &input.stage)
    {
        return Err(IntentScenarioRouteError::RequirementStageUnbound);
    }
    Ok(IntentScenarioRoute {
        schema_version: 1,
        operation: input.operation.clone(),
        stage: input.stage.clone(),
        intent_present: true,
        scenario_ids: input.scenarios.clone(),
        high_risk: input.high_risk,
        requirement: input.policy_plan.requirement.clone(),
    })
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VerificationResult {
    pub node_id: String,
    pub passed: bool,
    pub reused: bool,
    pub protected: bool,
    pub action: PlannedAction,
    pub state: PlannedState,
    pub reason: String,
    pub receipt_id: Option<String>,
    pub output_digest: Option<String>,
    pub output_truncated: bool,
    pub timed_out: bool,
    pub satisfied_by: PlannedSatisfaction,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VerificationExecutionRecord {
    pub node_id: String,
    pub command_digest: String,
    #[serde(default)]
    pub timeout_seconds: u64,
    #[serde(default)]
    pub deadline_ms: u128,
    pub spawned: bool,
    pub passed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command_result: Option<ObservedCommandResult>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub unmanaged_descendants_unproved: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cleanup_uncertainty: Option<CleanupUncertainty>,
    pub exit_code: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub termination_signal: Option<i32>,
    #[serde(rename = "stdout")]
    pub stdout_hex: String,
    #[serde(rename = "stderr")]
    pub stderr_hex: String,
    pub stdout_truncated: bool,
    pub stderr_truncated: bool,
    pub timed_out: bool,
    pub elapsed_ms: u128,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_output_capture: Option<TaskOutputCaptureRecord>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CapturedOutputStream {
    pub bytes_written: u64,
    pub sha256: String,
    pub complete: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskOutputCaptureRecord {
    pub max_bytes: u64,
    pub stdout: CapturedOutputStream,
    pub stderr: CapturedOutputStream,
    pub complete: bool,
}

pub fn task_output_capture_paths(directory: &Path, node_id: &str) -> (PathBuf, PathBuf) {
    let digest = Digest::sha256_bytes(node_id.as_bytes()).to_string();
    let name = digest.strip_prefix("sha256:").unwrap_or(&digest);
    (
        directory.join(format!("{name}.stdout")),
        directory.join(format!("{name}.stderr")),
    )
}

fn is_false(value: &bool) -> bool {
    !*value
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ObservedCommandResult {
    Succeeded,
    Failed,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DiagnosticSummary {
    pub severity: String,
    pub code: Option<String>,
    pub message: String,
    pub occurrences: usize,
    pub node_ids: Vec<String>,
}

type DiagnosticGroups = BTreeMap<(String, Option<String>, String), (usize, BTreeSet<String>)>;

pub fn summarize_diagnostics(records: &[VerificationExecutionRecord]) -> Vec<DiagnosticSummary> {
    let mut grouped = DiagnosticGroups::new();
    for record in records {
        let Some(bytes) = decode_hex_bytes(&record.stderr_hex) else {
            continue;
        };
        let text = String::from_utf8_lossy(&bytes);
        let text = strip_ansi_sequences(&text);
        let mut current_diagnostic: Option<(String, Option<String>, String)> = None;
        for line in text.lines() {
            if let Some((severity, code, message)) = parse_diagnostic_root(line) {
                if let Some(previous) = current_diagnostic.take() {
                    record_diagnostic(&mut grouped, previous, &record.node_id);
                }
                current_diagnostic = Some((severity, code, message));
                continue;
            }
            if let Some((_, code, _)) = current_diagnostic.as_mut()
                && code.is_none()
                && (line.contains("#[warn(")
                    || line.contains("#[deny(")
                    || line.contains("#[forbid("))
                && let Some(lint) = clippy_code(line)
            {
                *code = Some(lint);
            }
        }
        if let Some(diagnostic) = current_diagnostic {
            record_diagnostic(&mut grouped, diagnostic, &record.node_id);
        }
    }
    grouped
        .into_iter()
        .map(
            |((severity, code, message), (occurrences, node_ids))| DiagnosticSummary {
                severity,
                code,
                message,
                occurrences,
                node_ids: node_ids.into_iter().collect(),
            },
        )
        .collect()
}

fn record_diagnostic(
    grouped: &mut DiagnosticGroups,
    diagnostic: (String, Option<String>, String),
    node_id: &str,
) {
    let entry = grouped.entry(diagnostic).or_default();
    entry.0 += 1;
    entry.1.insert(node_id.to_owned());
}

fn decode_hex_bytes(value: &str) -> Option<Vec<u8>> {
    value
        .as_bytes()
        .chunks(2)
        .map(|pair| {
            let [high, low] = pair else {
                return None;
            };
            let high = ascii_hex_digit(*high)?;
            let low = ascii_hex_digit(*low)?;
            Some((high << 4) | low)
        })
        .collect()
}

fn ascii_hex_digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn strip_ansi_sequences(value: &str) -> String {
    let mut output = String::with_capacity(value.len());
    let mut chars = value.chars().peekable();
    while let Some(character) = chars.next() {
        if character == '\u{1b}' && chars.peek() == Some(&'[') {
            chars.next();
            for character in chars.by_ref() {
                if ('@'..='~').contains(&character) {
                    break;
                }
            }
        } else {
            output.push(character);
        }
    }
    output
}

fn parse_diagnostic_root(line: &str) -> Option<(String, Option<String>, String)> {
    let line = line.trim();
    let (severity, remainder) = ["warning", "error"]
        .into_iter()
        .find_map(|severity| line.strip_prefix(severity).map(|rest| (severity, rest)))?;
    let (code, message) = if let Some(rest) = remainder.strip_prefix('[') {
        let (code, message) = rest.split_once("]:")?;
        (Some(code.trim().to_owned()), message.trim())
    } else {
        (None, remainder.strip_prefix(':')?.trim())
    };
    if message.is_empty() || is_compiler_summary(message) {
        return None;
    }
    Some((severity.to_owned(), code, message.to_owned()))
}

fn is_compiler_summary(message: &str) -> bool {
    message.starts_with("could not compile ")
        || message.starts_with("aborting due to ")
        || (message.starts_with('`')
            && message.contains(" generated ")
            && (message.contains(" warning") || message.contains(" error")))
}

fn clippy_code(line: &str) -> Option<String> {
    let suffix = line.split_once("clippy::")?.1;
    let lint = suffix
        .chars()
        .take_while(|character| character.is_ascii_alphanumeric() || *character == '_')
        .collect::<String>();
    (!lint.is_empty()).then(|| format!("clippy::{lint}"))
}

pub const VERIFICATION_COVERAGE_MANIFEST_SCHEMA_VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VerificationCoverageManifest {
    pub schema_version: u32,
    pub source_program: String,
    pub source_args: Vec<String>,
    pub planning_program: String,
    pub planning_args: Vec<String>,
    pub planning_processes_spawned: usize,
    pub metadata_digest: String,
    pub workspace_members: Vec<String>,
    pub node_ids: Vec<String>,
    pub command_digests: Vec<String>,
}

impl VerificationCoverageManifest {
    pub fn validate(&self) -> Result<(), String> {
        if self.schema_version != VERIFICATION_COVERAGE_MANIFEST_SCHEMA_VERSION {
            return Err(format!(
                "unsupported verification coverage manifest schema {}",
                self.schema_version
            ));
        }
        if self.source_program.trim().is_empty()
            || self.planning_program.trim().is_empty()
            || self.planning_processes_spawned != 1
            || !is_sha256_digest(&self.metadata_digest)
            || self.workspace_members.is_empty()
            || self.workspace_members.len() != self.node_ids.len()
            || self.workspace_members.len() != self.command_digests.len()
        {
            return Err("verification coverage manifest identity or cardinality is invalid".into());
        }
        if self
            .workspace_members
            .windows(2)
            .any(|pair| pair[0] >= pair[1])
            || self.node_ids.windows(2).any(|pair| pair[0] >= pair[1])
            || self
                .workspace_members
                .iter()
                .any(|member| member.trim().is_empty())
            || self.node_ids.iter().any(|node| node.trim().is_empty())
        {
            return Err("verification coverage manifest members must be sorted and unique".into());
        }
        if self
            .workspace_members
            .iter()
            .zip(&self.node_ids)
            .any(|(member, node)| !node.ends_with(&format!("-package-{member}")))
            || self
                .command_digests
                .iter()
                .any(|digest| !is_sha256_digest(digest))
        {
            return Err("verification coverage manifest node/member mapping is invalid".into());
        }
        Ok(())
    }
}

impl VerificationNode {
    pub fn new(id: &str, kind: VerificationNodeKind, dependencies: Vec<String>) -> Self {
        Self {
            id: id.into(),
            kind,
            dependencies,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct VerificationGraph {
    nodes: BTreeMap<String, VerificationNode>,
    dependency_confidence: DependencyConfidence,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DependencyConfidence {
    #[default]
    Complete,
    Partial,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AffectedVerificationPlan {
    pub schema_version: u32,
    pub confidence: DependencyConfidence,
    pub candidate_tier: cockpit_protocol::VerificationTier,
    pub affected_node_ids: Vec<String>,
    pub escalated_node_ids: Vec<String>,
    pub escalated_tier: Option<cockpit_protocol::VerificationTier>,
    pub unknowns: Vec<String>,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum AffectedVerificationError {
    #[error(transparent)]
    InvalidGraph(#[from] GraphError),
    #[error("changed verification node is not present in the dependency graph: {0}")]
    ChangedNodeMissing(String),
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum GraphError {
    #[error("duplicate verification node {0}")]
    Duplicate(String),
    #[error("unknown verification dependency {0}")]
    UnknownDependency(String),
    #[error("verification graph contains a cycle")]
    Cycle,
}

impl VerificationGraph {
    pub fn set_dependency_confidence(&mut self, confidence: DependencyConfidence) {
        self.dependency_confidence = confidence;
    }

    pub fn dependency_confidence(&self) -> DependencyConfidence {
        self.dependency_confidence
    }

    pub fn add(&mut self, node: VerificationNode) -> Result<(), GraphError> {
        if self.nodes.contains_key(&node.id) {
            return Err(GraphError::Duplicate(node.id));
        }
        self.nodes.insert(node.id.clone(), node);
        Ok(())
    }

    pub fn plan(&self) -> Result<Vec<String>, GraphError> {
        let mut indegree = self
            .nodes
            .iter()
            .map(|(id, node)| (id.clone(), node.dependencies.len()))
            .collect::<BTreeMap<_, _>>();
        let mut reverse: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for node in self.nodes.values() {
            for dependency in &node.dependencies {
                if !self.nodes.contains_key(dependency) {
                    return Err(GraphError::UnknownDependency(dependency.clone()));
                }
                reverse
                    .entry(dependency.clone())
                    .or_default()
                    .push(node.id.clone());
            }
        }
        let mut queue = indegree
            .iter()
            .filter_map(|(id, count)| (*count == 0).then_some(id.clone()))
            .collect::<VecDeque<_>>();
        let mut order = Vec::new();
        while let Some(id) = queue.pop_front() {
            order.push(id.clone());
            if let Some(dependents) = reverse.get(&id) {
                for dependent in dependents {
                    let count = indegree.get_mut(dependent).expect("dependent exists");
                    *count -= 1;
                    if *count == 0 {
                        queue.push_back(dependent.clone());
                    }
                }
            }
        }
        if order.len() != self.nodes.len() {
            return Err(GraphError::Cycle);
        }
        Ok(order)
    }

    pub fn protected_ids(&self) -> BTreeSet<String> {
        self.nodes
            .values()
            .filter(|node| node.kind == VerificationNodeKind::Protected)
            .map(|node| node.id.clone())
            .collect()
    }

    pub fn affected_verification_plan(
        &self,
        changed_node_ids: &[String],
        candidate_tier: cockpit_protocol::VerificationTier,
    ) -> Result<AffectedVerificationPlan, AffectedVerificationError> {
        let order = self.plan()?;
        let mut reverse: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for node in self.nodes.values() {
            for dependency in &node.dependencies {
                reverse
                    .entry(dependency.clone())
                    .or_default()
                    .push(node.id.clone());
            }
        }
        for changed in changed_node_ids {
            if !self.nodes.contains_key(changed) {
                return Err(AffectedVerificationError::ChangedNodeMissing(
                    changed.clone(),
                ));
            }
        }
        let mut affected = BTreeSet::new();
        let mut queue = VecDeque::from(changed_node_ids.to_vec());
        while let Some(node_id) = queue.pop_front() {
            if !affected.insert(node_id.clone()) {
                continue;
            }
            if let Some(dependents) = reverse.get(&node_id) {
                queue.extend(dependents.iter().cloned());
            }
        }
        let (affected_node_ids, escalated_node_ids, escalated_tier, unknowns) =
            match self.dependency_confidence {
                DependencyConfidence::Complete => (
                    order
                        .iter()
                        .filter(|id| affected.contains(*id))
                        .cloned()
                        .collect(),
                    Vec::new(),
                    None,
                    Vec::new(),
                ),
                DependencyConfidence::Partial => {
                    let ids = order
                        .iter()
                        .filter(|id| affected.contains(*id))
                        .cloned()
                        .collect::<Vec<_>>();
                    (
                        ids.clone(),
                        ids,
                        Some(stronger_candidate_tier(candidate_tier)),
                        vec!["dependency_graph_partial".into()],
                    )
                }
                DependencyConfidence::Unknown => (
                    order.clone(),
                    order,
                    Some(stronger_candidate_tier(candidate_tier)),
                    vec!["dependency_graph_unknown".into()],
                ),
            };
        Ok(AffectedVerificationPlan {
            schema_version: 1,
            confidence: self.dependency_confidence,
            candidate_tier,
            affected_node_ids,
            escalated_node_ids,
            escalated_tier,
            unknowns,
        })
    }
}

fn stronger_candidate_tier(
    candidate: cockpit_protocol::VerificationTier,
) -> cockpit_protocol::VerificationTier {
    if candidate.rank() >= cockpit_protocol::VerificationTier::T2.rank() {
        candidate
    } else {
        cockpit_protocol::VerificationTier::T2
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReuseCandidate {
    pub receipt: Option<ReusableReceipt>,
    pub current_context: EvidenceContext,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProtectedGateClass {
    Security,
    Scope,
    Governance,
    Coverage,
    SourceBound,
    ProjectCommand,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum VerificationReusePolicy {
    Protected(ProtectedGateClass),
    Reusable,
    NeverReuse,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerificationCommand {
    pub id: String,
    pub program: String,
    pub args: Vec<String>,
    pub current_dir: Option<PathBuf>,
    pub dependencies: Vec<String>,
    reuse_policy: VerificationReusePolicy,
    reuse_candidate: Option<ReuseCandidate>,
    logical_identity: Option<(String, Vec<String>)>,
    environment: Vec<(std::ffi::OsString, std::ffi::OsString)>,
    clear_environment: bool,
    resource_weight: usize,
    timeout_seconds: u64,
    precise_timeout: Option<Duration>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VerificationCommandInputIdentity {
    pub schema_version: u32,
    pub platform_os: String,
    pub platform_arch: String,
    pub program: String,
    pub args: Vec<String>,
    pub cwd_bytes: Option<Vec<u8>>,
    pub resource_weight: usize,
    pub clear_environment: bool,
    pub timeout_seconds: u64,
    pub dependencies: Vec<String>,
    pub environment_complete: bool,
    pub environment_digest: String,
    pub environment_keys_digest: String,
    pub command_digest: String,
}

impl VerificationCommand {
    pub fn new(
        id: &str,
        program: &str,
        args: Vec<String>,
        reuse_policy: VerificationReusePolicy,
    ) -> Self {
        Self {
            id: id.into(),
            program: program.into(),
            args,
            current_dir: None,
            dependencies: Vec::new(),
            reuse_policy,
            reuse_candidate: None,
            logical_identity: None,
            environment: Vec::new(),
            clear_environment: false,
            resource_weight: 1,
            timeout_seconds: DEFAULT_EXECUTION_SECONDS,
            precise_timeout: None,
        }
    }

    pub fn new_pinned(
        id: &str,
        execution_program: &str,
        execution_args: Vec<String>,
        logical_program: &str,
        logical_args: Vec<String>,
        reuse_policy: VerificationReusePolicy,
    ) -> Self {
        let mut command = Self::new(id, execution_program, execution_args, reuse_policy);
        command.logical_identity = Some((logical_program.into(), logical_args));
        command
    }

    pub fn with_reuse_candidate(
        mut self,
        receipt: Option<ReusableReceipt>,
        current_context: EvidenceContext,
    ) -> Self {
        self.reuse_candidate = Some(ReuseCandidate {
            receipt,
            current_context,
        });
        self
    }

    pub fn with_current_dir(mut self, current_dir: impl Into<PathBuf>) -> Self {
        self.current_dir = Some(current_dir.into());
        self
    }

    pub fn with_dependencies(mut self, dependencies: Vec<String>) -> Self {
        self.dependencies = dependencies;
        self
    }

    pub fn with_environment(
        mut self,
        environment: Vec<(std::ffi::OsString, std::ffi::OsString)>,
    ) -> Self {
        self.environment = environment;
        self
    }

    pub fn with_cleared_environment(mut self) -> Self {
        self.clear_environment = true;
        self
    }

    pub fn with_resource_weight(mut self, weight: usize) -> Self {
        self.resource_weight = weight;
        self
    }

    pub fn resource_weight(&self) -> usize {
        self.resource_weight
    }

    pub fn with_timeout_seconds(mut self, timeout_seconds: u64) -> Self {
        self.timeout_seconds = timeout_seconds;
        self.precise_timeout = None;
        self
    }

    pub fn with_nonreusable_timeout(mut self, timeout: Duration) -> Result<Self, String> {
        if self.reuse_policy != VerificationReusePolicy::NeverReuse
            || timeout.is_zero()
            || timeout > Duration::from_secs(MAX_ALLOWED_EXECUTION_SECONDS)
        {
            return Err("precise local timeout requires a non-reusable command and a positive bounded duration".into());
        }
        self.timeout_seconds = timeout.as_secs() + u64::from(timeout.subsec_nanos() != 0);
        self.precise_timeout = (timeout.subsec_nanos() != 0).then_some(timeout);
        Ok(self)
    }

    fn timeout(&self) -> Duration {
        self.precise_timeout
            .unwrap_or_else(|| Duration::from_secs(self.timeout_seconds))
    }

    pub fn timeout_seconds(&self) -> u64 {
        self.timeout_seconds
    }

    pub fn input_identity(&self) -> VerificationCommandInputIdentity {
        let (program, args) = self
            .logical_identity
            .as_ref()
            .map_or((&self.program, &self.args), |(p, a)| (p, a));
        let environment = self
            .environment
            .iter()
            .map(|(k, v)| (k.as_encoded_bytes(), v.as_encoded_bytes()))
            .collect::<Vec<_>>();
        let keys = self
            .environment
            .iter()
            .map(|(k, _)| k.as_encoded_bytes())
            .collect::<Vec<_>>();
        let environment_complete = cfg!(unix)
            && (self.clear_environment
                || std::env::vars_os()
                    .all(|(k, _)| self.environment.iter().any(|(name, _)| name == &k)));
        VerificationCommandInputIdentity {
            schema_version: 1,
            platform_os: std::env::consts::OS.into(),
            platform_arch: std::env::consts::ARCH.into(),
            program: program.clone(),
            args: args.clone(),
            cwd_bytes: self
                .current_dir
                .as_ref()
                .map(|p| p.as_os_str().as_encoded_bytes().to_vec()),
            resource_weight: self.resource_weight,
            clear_environment: self.clear_environment,
            timeout_seconds: self.timeout_seconds,
            dependencies: self.dependencies.clone(),
            environment_complete,
            environment_digest: Digest::sha256_bytes(
                &serde_json::to_vec(&environment).expect("OS environment serializable"),
            )
            .to_string(),
            environment_keys_digest: Digest::sha256_bytes(
                &serde_json::to_vec(&keys).expect("OS keys serializable"),
            )
            .to_string(),
            command_digest: self.command_digest(),
        }
    }

    pub fn full_effective_environment_digest(&self) -> Option<String> {
        if !cfg!(unix) {
            return None;
        }
        let mut environment = if self.clear_environment {
            BTreeMap::new()
        } else {
            std::env::vars_os().collect::<BTreeMap<_, _>>()
        };
        environment.extend(self.environment.iter().cloned());
        let identity = environment
            .iter()
            .map(|(name, value)| (name.as_encoded_bytes(), value.as_encoded_bytes()))
            .collect::<Vec<_>>();
        serde_json::to_vec(&identity)
            .ok()
            .map(|bytes| Digest::sha256_bytes(&bytes).to_string())
    }

    pub fn command_digest(&self) -> String {
        let current_dir = self
            .current_dir
            .as_ref()
            .map(|path| path.as_os_str().as_encoded_bytes());
        let (program, args) = self
            .logical_identity
            .as_ref()
            .map_or((&self.program, &self.args), |(program, args)| {
                (program, args)
            });
        let environment = self
            .environment
            .iter()
            .map(|(key, value)| (key.as_encoded_bytes(), value.as_encoded_bytes()))
            .collect::<Vec<_>>();
        let identity = serde_json::to_vec(&(
            program,
            args,
            current_dir,
            self.resource_weight,
            self.timeout_seconds,
            self.clear_environment,
            environment,
        ))
        .expect("verification command identity is serializable");
        Digest::sha256_bytes(&identity).to_string()
    }

    pub fn reuse_policy(&self) -> &VerificationReusePolicy {
        &self.reuse_policy
    }

    fn is_protected(&self) -> bool {
        matches!(&self.reuse_policy, VerificationReusePolicy::Protected(_))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlannedAction {
    Reuse,
    Execute,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlannedState {
    Fresh,
    Stale,
    Unknown,
    NotApplicable,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PlannedReason {
    Evidence(ReuseReason),
    ReuseNotConfigured,
    DependencyRerunRequired,
}

impl PlannedReason {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Evidence(ReuseReason::FreshExactBinding) => "fresh_exact_binding",
            Self::Evidence(ReuseReason::ProtectedNode) => "protected_node",
            Self::Evidence(ReuseReason::EvidenceMissing) => "evidence_missing",
            Self::Evidence(ReuseReason::ReceiptInvalid) => "receipt_invalid",
            Self::Evidence(ReuseReason::ReceiptFailed) => "receipt_failed",
            Self::Evidence(ReuseReason::ReceiptFromFuture) => "receipt_from_future",
            Self::Evidence(ReuseReason::EvidenceExpired) => "evidence_expired",
            Self::Evidence(ReuseReason::BindingMismatch) => "binding_mismatch",
            Self::ReuseNotConfigured => "reuse_not_configured",
            Self::DependencyRerunRequired => "dependency_rerun_required",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlannedSatisfaction {
    Execution,
    ReusedReceipt,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlannedVerificationCommand {
    pub command: VerificationCommand,
    pub action: PlannedAction,
    pub state: PlannedState,
    pub reason: PlannedReason,
    pub binding_mismatches: Vec<String>,
    pub receipt_id: Option<String>,
    pub satisfied_by: PlannedSatisfaction,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerificationExecutionPlan {
    commands: Vec<PlannedVerificationCommand>,
    planning_elapsed_ms: u128,
}

impl VerificationExecutionPlan {
    pub fn commands(&self) -> &[PlannedVerificationCommand] {
        &self.commands
    }

    pub fn planning_elapsed_ms(&self) -> u128 {
        self.planning_elapsed_ms
    }

    pub fn cost_estimate(
        &self,
        max_workers: usize,
        max_resource_units: usize,
    ) -> VerificationCostEstimate {
        let nodes_planned = self.commands.len();
        let nodes_to_execute = self
            .commands
            .iter()
            .filter(|entry| entry.action == PlannedAction::Execute)
            .count();
        let nodes_reused = self
            .commands
            .iter()
            .filter(|entry| entry.action == PlannedAction::Reuse)
            .count();
        let resource_units = self
            .commands
            .iter()
            .filter(|entry| entry.action == PlannedAction::Execute)
            .map(|entry| entry.command.resource_weight)
            .sum();
        let mut unknowns = Vec::new();
        if max_workers == 0 {
            unknowns.push("worker_budget_unknown".into());
        }
        if max_resource_units == 0 {
            unknowns.push("resource_budget_unknown".into());
        }
        if max_resource_units > 0 && resource_units > max_resource_units {
            unknowns.push("resource_budget_exceeded".into());
        }
        if self
            .commands
            .iter()
            .any(|entry| entry.state == PlannedState::Unknown)
        {
            unknowns.push("verification_state_unknown".into());
        }
        let confidence = if max_workers == 0 || max_resource_units == 0 {
            VerificationCostConfidence::Unknown
        } else if unknowns.is_empty() {
            VerificationCostConfidence::Complete
        } else {
            VerificationCostConfidence::Partial
        };
        let estimated_parallelism = if nodes_to_execute == 0 {
            0
        } else {
            max_workers.min(nodes_to_execute)
        };
        VerificationCostEstimate {
            schema_version: VERIFICATION_COST_SCHEMA_VERSION,
            confidence,
            nodes_planned,
            nodes_to_execute,
            nodes_reused,
            resource_units,
            estimated_parallelism,
            planning_elapsed_ms: self.planning_elapsed_ms,
            advisory_only: true,
            unknowns,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VerificationReceipt {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work_item_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime_digest: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_seconds: Option<u64>,
    pub results: Vec<VerificationResult>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub execution_records: Vec<VerificationExecutionRecord>,
    pub receipt_candidates: Vec<ReusableReceipt>,
    pub nodes_planned: usize,
    pub nodes_executed: usize,
    pub nodes_reused: usize,
    pub rerun_stale: usize,
    pub rerun_unknown: usize,
    pub protected_nodes_executed: usize,
    pub protected_nodes_skipped: usize,
    pub planning_elapsed_ms: u128,
    pub execution_elapsed_ms: u128,
    pub processes_spawned: usize,
    #[serde(default)]
    pub max_concurrent_processes: usize,
    pub process_spawn_failures: usize,
    pub git_calls: usize,
    pub files_read: usize,
    pub files_hashed: usize,
    pub elapsed_ms: u128,
    pub passed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan_receipt: Option<VerificationPlanReceipt>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_observation: Option<VerificationCostObservation>,
}

pub const VERIFICATION_COST_SCHEMA_VERSION: u32 = 1;

fn is_sha256_digest(value: &str) -> bool {
    let Some(hex) = value.strip_prefix("sha256:") else {
        return false;
    };
    hex.len() == 64
        && hex
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VerificationCostConfidence {
    Complete,
    Partial,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VerificationCostEstimate {
    pub schema_version: u32,
    pub confidence: VerificationCostConfidence,
    pub nodes_planned: usize,
    pub nodes_to_execute: usize,
    pub nodes_reused: usize,
    pub resource_units: usize,
    pub estimated_parallelism: usize,
    pub planning_elapsed_ms: u128,
    pub advisory_only: bool,
    pub unknowns: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VerificationCostObservation {
    pub schema_version: u32,
    pub confidence: VerificationCostConfidence,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime_digest: Option<String>,
    pub nodes_planned: usize,
    pub nodes_executed: usize,
    pub nodes_reused: usize,
    pub protected_nodes_executed: usize,
    pub processes_spawned: usize,
    pub max_concurrent_processes: usize,
    pub planning_elapsed_ms: u128,
    pub execution_elapsed_ms: u128,
    pub elapsed_ms: u128,
    pub passed: bool,
    pub advisory_only: bool,
    pub unknowns: Vec<String>,
}

impl VerificationReceipt {
    pub fn cost_observation(&self) -> VerificationCostObservation {
        let mut observation = self.derive_cost_observation();
        if let Some(cached) = &self.cost_observation
            && self.validate_cost_observation(cached).is_err()
        {
            observation.confidence = VerificationCostConfidence::Unknown;
            observation.unknowns.push("cost_observation_invalid".into());
        }
        observation.unknowns.sort();
        observation.unknowns.dedup();
        observation
    }

    pub fn validate_cost_observation(
        &self,
        observation: &VerificationCostObservation,
    ) -> Result<(), CostObservationError> {
        if observation != &self.derive_cost_observation() {
            return Err(CostObservationError::Mismatch);
        }
        Ok(())
    }

    fn derive_cost_observation(&self) -> VerificationCostObservation {
        let mut unknowns = Vec::new();
        if self
            .repository_id
            .as_deref()
            .is_none_or(|value| !is_sha256_digest(value))
        {
            unknowns.push("repository_identity_unknown".into());
            if self.repository_id.is_some() {
                unknowns.push("repository_identity_invalid".into());
            }
        }
        if self.runtime_version.as_deref().is_none_or(str::is_empty)
            || self
                .runtime_digest
                .as_deref()
                .is_none_or(|value| !is_sha256_digest(value))
        {
            unknowns.push("runtime_identity_unknown".into());
            if self.runtime_version.as_deref().is_some_and(str::is_empty)
                || self
                    .runtime_digest
                    .as_deref()
                    .is_some_and(|value| !is_sha256_digest(value))
            {
                unknowns.push("runtime_identity_invalid".into());
            }
        }
        VerificationCostObservation {
            schema_version: VERIFICATION_COST_SCHEMA_VERSION,
            confidence: if unknowns.is_empty() {
                VerificationCostConfidence::Complete
            } else {
                VerificationCostConfidence::Unknown
            },
            repository_id: self.repository_id.clone(),
            runtime_version: self.runtime_version.clone(),
            runtime_digest: self.runtime_digest.clone(),
            nodes_planned: self.nodes_planned,
            nodes_executed: self.nodes_executed,
            nodes_reused: self.nodes_reused,
            protected_nodes_executed: self.protected_nodes_executed,
            processes_spawned: self.processes_spawned,
            max_concurrent_processes: self.max_concurrent_processes,
            planning_elapsed_ms: self.planning_elapsed_ms,
            execution_elapsed_ms: self.execution_elapsed_ms,
            elapsed_ms: self.elapsed_ms,
            passed: self.passed,
            advisory_only: true,
            unknowns,
        }
    }
}

#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum CostObservationError {
    #[error("persisted cost observation does not match its execution receipt")]
    Mismatch,
}

pub const VERIFICATION_PLAN_RECEIPT_SCHEMA_VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VerificationPlanReceipt {
    pub schema_version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work_item_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository_snapshot_digest: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_revision: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_seconds: Option<u64>,
    pub stage: cockpit_protocol::VerificationStage,
    pub initial_tier: cockpit_protocol::VerificationTier,
    pub final_tier: cockpit_protocol::VerificationTier,
    pub assurance: cockpit_protocol::EvidenceAssurance,
    #[serde(default)]
    pub required_tier: Option<cockpit_protocol::VerificationTier>,
    #[serde(default)]
    pub required_assurance: Option<cockpit_protocol::EvidenceAssurance>,
    #[serde(default)]
    pub policy_refs: Vec<String>,
    #[serde(default)]
    pub affected_paths: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dependency_confidence: Option<DependencyConfidence>,
    pub selection_reasons: Vec<String>,
    pub executed_nodes: Vec<String>,
    pub reused_nodes: Vec<String>,
    pub shared_nodes: Vec<String>,
    pub escalations: Vec<String>,
    pub planning_elapsed_ms: u128,
    pub execution_elapsed_ms: u128,
    pub saved_executions: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coverage_manifest: Option<VerificationCoverageManifest>,
}

impl VerificationPlanReceipt {
    pub fn new(
        stage: cockpit_protocol::VerificationStage,
        initial_tier: cockpit_protocol::VerificationTier,
        final_tier: cockpit_protocol::VerificationTier,
        assurance: cockpit_protocol::EvidenceAssurance,
        selection_reasons: Vec<String>,
        escalations: Vec<String>,
    ) -> Result<Self, String> {
        if final_tier.rank() < initial_tier.rank() {
            return Err("verification tier downgrade requires an explicit decision".into());
        }
        Ok(Self {
            schema_version: VERIFICATION_PLAN_RECEIPT_SCHEMA_VERSION,
            work_item_id: None,
            repository_id: None,
            repository_snapshot_digest: None,
            base_revision: None,
            timeout_seconds: None,
            stage,
            initial_tier,
            final_tier,
            assurance,
            required_tier: None,
            required_assurance: None,
            policy_refs: Vec::new(),
            affected_paths: Vec::new(),
            dependency_confidence: None,
            selection_reasons,
            executed_nodes: Vec::new(),
            reused_nodes: Vec::new(),
            shared_nodes: Vec::new(),
            escalations,
            planning_elapsed_ms: 0,
            execution_elapsed_ms: 0,
            saved_executions: 0,
            coverage_manifest: None,
        })
    }

    pub fn validate_monotonic(&self) -> Result<(), String> {
        if self.schema_version != VERIFICATION_PLAN_RECEIPT_SCHEMA_VERSION {
            return Err(format!(
                "unsupported verification plan receipt schema {}",
                self.schema_version
            ));
        }
        if self.final_tier.rank() < self.initial_tier.rank() {
            return Err("verification tier downgrade requires an explicit decision".into());
        }
        if let Some(timeout_seconds) = self.timeout_seconds {
            validate_timeout_seconds(timeout_seconds, "plan-receipt")
                .map_err(|error| error.to_string())?;
        }
        if let Some(required_tier) = self.required_tier
            && self.final_tier.rank() < required_tier.rank()
        {
            return Err("verification plan does not satisfy its required tier".into());
        }
        if let Some(required_assurance) = self.required_assurance
            && self.assurance.rank() < required_assurance.rank()
        {
            return Err("verification plan does not satisfy its required assurance".into());
        }
        Ok(())
    }
}

pub const PHYSICAL_EXECUTION_SCHEMA_VERSION: u32 = 1;
pub const WORK_ITEM_EVIDENCE_RECEIPT_SCHEMA_VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PhysicalExecutionKey {
    pub schema_version: u32,
    pub repository_id: Digest,
    pub repository_snapshot_digest: Digest,
    pub command_digest: Digest,
    pub environment_digest: Digest,
    pub runtime_digest: Digest,
    pub toolchain_digest: Digest,
}

impl PhysicalExecutionKey {
    pub fn new(
        repository_id: Digest,
        repository_snapshot_digest: Digest,
        command_digest: Digest,
        environment_digest: Digest,
        runtime_digest: Digest,
        toolchain_digest: Digest,
    ) -> Self {
        Self {
            schema_version: PHYSICAL_EXECUTION_SCHEMA_VERSION,
            repository_id,
            repository_snapshot_digest,
            command_digest,
            environment_digest,
            runtime_digest,
            toolchain_digest,
        }
    }

    pub fn validate(&self) -> Result<(), PhysicalExecutionError> {
        if self.schema_version != PHYSICAL_EXECUTION_SCHEMA_VERSION {
            return Err(PhysicalExecutionError::UnsupportedSchema);
        }
        for (name, digest) in [
            ("repository_id", &self.repository_id),
            (
                "repository_snapshot_digest",
                &self.repository_snapshot_digest,
            ),
            ("command_digest", &self.command_digest),
            ("environment_digest", &self.environment_digest),
            ("runtime_digest", &self.runtime_digest),
            ("toolchain_digest", &self.toolchain_digest),
        ] {
            if digest.as_str().parse::<Digest>().is_err() {
                return Err(PhysicalExecutionError::InvalidDigest(name));
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PhysicalExecution {
    pub schema_version: u32,
    pub key: PhysicalExecutionKey,
    pub execution_id: Digest,
}

impl PhysicalExecution {
    pub fn new(key: PhysicalExecutionKey) -> Result<Self, PhysicalExecutionError> {
        key.validate()?;
        let execution_id = cockpit_protocol::digest_json(&key)
            .map_err(|_| PhysicalExecutionError::Serialization)?;
        Ok(Self {
            schema_version: PHYSICAL_EXECUTION_SCHEMA_VERSION,
            key,
            execution_id,
        })
    }

    pub fn validate(&self) -> Result<(), PhysicalExecutionError> {
        if self.schema_version != PHYSICAL_EXECUTION_SCHEMA_VERSION {
            return Err(PhysicalExecutionError::UnsupportedSchema);
        }
        self.key.validate()?;
        let expected = Self::new(self.key.clone())?;
        if expected.execution_id != self.execution_id {
            return Err(PhysicalExecutionError::IdentityMismatch);
        }
        Ok(())
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ExecutionResultBody<'a> {
    schema_version: u32,
    physical_execution_id: &'a Digest,
    key: &'a PhysicalExecutionKey,
    passed: bool,
    output_digest: &'a Digest,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExecutionResult {
    pub schema_version: u32,
    pub physical_execution_id: Digest,
    pub key: PhysicalExecutionKey,
    pub passed: bool,
    pub output_digest: Digest,
    pub result_digest: Digest,
}

impl ExecutionResult {
    pub fn new(
        physical_execution: &PhysicalExecution,
        passed: bool,
        output_digest: Digest,
    ) -> Result<Self, PhysicalExecutionError> {
        physical_execution.validate()?;
        let mut result = Self {
            schema_version: PHYSICAL_EXECUTION_SCHEMA_VERSION,
            physical_execution_id: physical_execution.execution_id.clone(),
            key: physical_execution.key.clone(),
            passed,
            output_digest,
            result_digest: Digest::sha256_bytes(b"uninitialized"),
        };
        result.result_digest = result.recompute_digest()?;
        Ok(result)
    }

    pub fn recompute_digest(&self) -> Result<Digest, PhysicalExecutionError> {
        let body = ExecutionResultBody {
            schema_version: self.schema_version,
            physical_execution_id: &self.physical_execution_id,
            key: &self.key,
            passed: self.passed,
            output_digest: &self.output_digest,
        };
        let bytes = serde_json::to_vec(&body).map_err(|_| PhysicalExecutionError::Serialization)?;
        Ok(Digest::sha256_bytes(&bytes))
    }

    pub fn validate(&self) -> Result<(), PhysicalExecutionError> {
        if self.schema_version != PHYSICAL_EXECUTION_SCHEMA_VERSION {
            return Err(PhysicalExecutionError::UnsupportedSchema);
        }
        self.key.validate()?;
        let physical = PhysicalExecution::new(self.key.clone())?;
        if physical.execution_id != self.physical_execution_id {
            return Err(PhysicalExecutionError::IdentityMismatch);
        }
        if self.output_digest.as_str().parse::<Digest>().is_err()
            || self.recompute_digest()? != self.result_digest
        {
            return Err(PhysicalExecutionError::IdentityMismatch);
        }
        Ok(())
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct WorkItemEvidenceReceiptBody<'a> {
    schema_version: u32,
    work_item_id: &'a str,
    repository_id: &'a Digest,
    physical_execution_id: &'a Digest,
    execution_result_digest: &'a Digest,
    passed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorkItemEvidenceReceipt {
    pub schema_version: u32,
    pub work_item_id: String,
    pub repository_id: Digest,
    pub physical_execution_id: Digest,
    pub execution_result_digest: Digest,
    pub passed: bool,
    pub receipt_digest: Digest,
}

impl WorkItemEvidenceReceipt {
    pub fn bind(
        work_item_id: &str,
        execution_result: &ExecutionResult,
    ) -> Result<Self, PhysicalExecutionError> {
        execution_result.validate()?;
        if work_item_id.trim().is_empty() {
            return Err(PhysicalExecutionError::EmptyWorkItemIdentity);
        }
        let mut receipt = Self {
            schema_version: WORK_ITEM_EVIDENCE_RECEIPT_SCHEMA_VERSION,
            work_item_id: work_item_id.into(),
            repository_id: execution_result.key.repository_id.clone(),
            physical_execution_id: execution_result.physical_execution_id.clone(),
            execution_result_digest: execution_result.result_digest.clone(),
            passed: execution_result.passed,
            receipt_digest: Digest::sha256_bytes(b"uninitialized"),
        };
        receipt.receipt_digest = receipt.recompute_digest()?;
        Ok(receipt)
    }

    pub fn recompute_digest(&self) -> Result<Digest, PhysicalExecutionError> {
        let body = WorkItemEvidenceReceiptBody {
            schema_version: self.schema_version,
            work_item_id: &self.work_item_id,
            repository_id: &self.repository_id,
            physical_execution_id: &self.physical_execution_id,
            execution_result_digest: &self.execution_result_digest,
            passed: self.passed,
        };
        let bytes = serde_json::to_vec(&body).map_err(|_| PhysicalExecutionError::Serialization)?;
        Ok(Digest::sha256_bytes(&bytes))
    }

    pub fn validate_for(
        &self,
        expected_work_item_id: &str,
        expected_repository_id: &Digest,
        execution_result: &ExecutionResult,
    ) -> Result<(), PhysicalExecutionError> {
        if self.schema_version != WORK_ITEM_EVIDENCE_RECEIPT_SCHEMA_VERSION {
            return Err(PhysicalExecutionError::UnsupportedSchema);
        }
        execution_result.validate()?;
        if self.work_item_id != expected_work_item_id
            || &self.repository_id != expected_repository_id
            || self.physical_execution_id != execution_result.physical_execution_id
            || self.execution_result_digest != execution_result.result_digest
            || self.passed != execution_result.passed
            || self.recompute_digest()? != self.receipt_digest
        {
            return Err(PhysicalExecutionError::WorkItemBindingMismatch);
        }
        Ok(())
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum PhysicalExecutionError {
    #[error("unsupported physical execution schema version")]
    UnsupportedSchema,
    #[error("{0} must be a valid SHA-256 digest")]
    InvalidDigest(&'static str),
    #[error("physical execution identity does not match its key")]
    IdentityMismatch,
    #[error("physical execution result cannot be serialized")]
    Serialization,
    #[error("Work Item identity must not be empty")]
    EmptyWorkItemIdentity,
    #[error("Work Item evidence receipt does not match its Work Item and execution result")]
    WorkItemBindingMismatch,
    #[error("physical execution key is invalid")]
    InvalidKey,
    #[error("physical execution operation failed: {0}")]
    Operation(String),
}

struct PhysicalFlightState {
    result: Mutex<Option<Result<Arc<ExecutionResult>, String>>>,
    ready: Condvar,
}

#[derive(Default)]
pub struct PhysicalSingleFlightCoordinator {
    flights: Mutex<BTreeMap<String, Arc<PhysicalFlightState>>>,
}

impl PhysicalSingleFlightCoordinator {
    pub fn execute<F>(
        &self,
        key: PhysicalExecutionKey,
        operation: F,
    ) -> Result<Arc<ExecutionResult>, String>
    where
        F: FnOnce(PhysicalExecution) -> Result<ExecutionResult, PhysicalExecutionError>,
    {
        let physical = PhysicalExecution::new(key).map_err(|_| "physical_execution_key_invalid")?;
        let map_key = physical.execution_id.to_string();
        let (state, leader) = {
            let mut flights = self
                .flights
                .lock()
                .map_err(|_| "physical_single_flight_registry_poisoned".to_string())?;
            if let Some(state) = flights.get(&map_key) {
                (Arc::clone(state), false)
            } else {
                let state = Arc::new(PhysicalFlightState {
                    result: Mutex::new(None),
                    ready: Condvar::new(),
                });
                flights.insert(map_key.clone(), Arc::clone(&state));
                (state, true)
            }
        };

        if !leader {
            let mut result = state
                .result
                .lock()
                .map_err(|_| "physical_single_flight_result_poisoned".to_string())?;
            while result.is_none() {
                result = state
                    .ready
                    .wait(result)
                    .map_err(|_| "physical_single_flight_result_poisoned".to_string())?;
            }
            return result
                .as_ref()
                .expect("physical single-flight result initialized")
                .clone();
        }

        let expected_physical = physical.clone();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| operation(physical)))
            .map_err(|_| "physical_single_flight_operation_panicked".to_string())
            .and_then(|result| match result {
                Ok(result) => {
                    if result.physical_execution_id != expected_physical.execution_id
                        || result.key != expected_physical.key
                    {
                        return Err("physical_execution_result_identity_mismatch".into());
                    }
                    result
                        .validate()
                        .map(|()| Arc::new(result))
                        .map_err(|error| error.to_string())
                }
                Err(error) => Err(error.to_string()),
            });
        {
            let mut stored = state
                .result
                .lock()
                .map_err(|_| "physical_single_flight_result_poisoned".to_string())?;
            *stored = Some(result.clone());
            state.ready.notify_all();
        }
        if let Ok(mut flights) = self.flights.lock()
            && flights
                .get(&map_key)
                .is_some_and(|current| Arc::ptr_eq(current, &state))
        {
            flights.remove(&map_key);
        }
        result
    }

    pub fn active_count(&self) -> Result<usize, String> {
        self.flights
            .lock()
            .map(|flights| flights.len())
            .map_err(|_| "physical_single_flight_registry_poisoned".into())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SingleFlightKey {
    pub repository_id: String,
    pub work_item_id: String,
    pub command_digest: String,
    pub runtime_digest: String,
}

impl SingleFlightKey {
    fn map_key(&self) -> String {
        serde_json::to_string(self).expect("single-flight key is serializable")
    }

    fn is_valid(&self) -> bool {
        !self.repository_id.trim().is_empty()
            && !self.work_item_id.trim().is_empty()
            && self.command_digest.starts_with("sha256:")
            && self.runtime_digest.starts_with("sha256:")
    }
}

struct SingleFlightState {
    result: Mutex<Option<Result<Arc<VerificationReceipt>, String>>>,
    ready: Condvar,
}

#[derive(Default)]
pub struct SingleFlightCoordinator {
    flights: Mutex<BTreeMap<String, Arc<SingleFlightState>>>,
}

impl SingleFlightCoordinator {
    pub fn execute<F>(
        &self,
        key: SingleFlightKey,
        operation: F,
    ) -> Result<Arc<VerificationReceipt>, String>
    where
        F: FnOnce() -> Result<VerificationReceipt, ExecutionError>,
    {
        if !key.is_valid() {
            return Err("single_flight_key_invalid".into());
        }
        let map_key = key.map_key();
        let (state, leader) = {
            let mut flights = self
                .flights
                .lock()
                .map_err(|_| "single_flight_registry_poisoned".to_string())?;
            if let Some(state) = flights.get(&map_key) {
                (Arc::clone(state), false)
            } else {
                let state = Arc::new(SingleFlightState {
                    result: Mutex::new(None),
                    ready: Condvar::new(),
                });
                flights.insert(map_key.clone(), Arc::clone(&state));
                (state, true)
            }
        };

        if !leader {
            let mut result = state
                .result
                .lock()
                .map_err(|_| "single_flight_result_poisoned".to_string())?;
            while result.is_none() {
                result = state
                    .ready
                    .wait(result)
                    .map_err(|_| "single_flight_result_poisoned".to_string())?;
            }
            return result
                .as_ref()
                .expect("single-flight result initialized")
                .clone();
        }

        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(operation))
            .map_err(|_| "single_flight_operation_panicked".to_string())
            .and_then(|result| result.map(Arc::new).map_err(|error| error.to_string()));
        {
            let mut stored = state
                .result
                .lock()
                .map_err(|_| "single_flight_result_poisoned".to_string())?;
            *stored = Some(result.clone());
            state.ready.notify_all();
        }
        if let Ok(mut flights) = self.flights.lock()
            && flights
                .get(&map_key)
                .is_some_and(|current| Arc::ptr_eq(current, &state))
        {
            flights.remove(&map_key);
        }
        result
    }

    pub fn active_count(&self) -> Result<usize, String> {
        self.flights
            .lock()
            .map(|flights| flights.len())
            .map_err(|_| "single_flight_registry_poisoned".into())
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ExecutionError {
    #[error("worker count must be greater than zero")]
    InvalidWorkerCount,
    #[error("task output capture requires a finite nonzero byte budget")]
    InvalidTaskOutputCaptureBudget,
    #[error("task output capture requires commands that cannot reuse receipts")]
    TaskOutputCaptureCannotReuse,
    #[error("task output capture directory is not a controlled regular directory")]
    InvalidTaskOutputCaptureDirectory,
    #[error("resource budget must be greater than zero")]
    InvalidResourceBudget,
    #[error("verification command {0} exceeds the resource budget")]
    CommandExceedsResourceBudget(String),
    #[error(
        "verification command {command} has timeout {timeout_seconds}s outside the finite range 1..={max_seconds}s"
    )]
    InvalidTimeout {
        command: String,
        timeout_seconds: u64,
        max_seconds: u64,
    },
    #[error("verification worker mutex was poisoned")]
    WorkerPoisoned,
    #[error(transparent)]
    InvalidGraph(#[from] GraphError),
}

pub fn plan_verification_commands(
    commands: Vec<VerificationCommand>,
    now_epoch_seconds: i64,
) -> Result<VerificationExecutionPlan, ExecutionError> {
    let started = Instant::now();
    let mut graph = VerificationGraph::default();
    let mut by_id = BTreeMap::new();
    for command in commands {
        validate_timeout_seconds(command.timeout_seconds, &command.id)?;
        graph.add(VerificationNode::new(
            &command.id,
            if command.is_protected() {
                VerificationNodeKind::Protected
            } else if command.reuse_policy == VerificationReusePolicy::Reusable {
                VerificationNodeKind::Reusable
            } else {
                VerificationNodeKind::ProjectCommand
            },
            command.dependencies.clone(),
        ))?;
        by_id.insert(command.id.clone(), command);
    }

    let order = graph.plan()?;
    let mut actions = BTreeMap::new();
    let mut planned = Vec::with_capacity(order.len());
    for id in order {
        let command = by_id.remove(&id).expect("planned command exists");
        let (mut action, mut state, mut reason, receipt_id) =
            classify_command(&command, now_epoch_seconds);

        if action == PlannedAction::Reuse
            && command
                .dependencies
                .iter()
                .any(|dependency| actions.get(dependency) == Some(&PlannedAction::Execute))
        {
            action = PlannedAction::Execute;
            state = PlannedState::Stale;
            reason = PlannedReason::DependencyRerunRequired;
        }
        let binding_mismatches = if reason == PlannedReason::Evidence(ReuseReason::BindingMismatch)
        {
            binding_mismatch_fields(&command)
        } else {
            Vec::new()
        };
        actions.insert(id, action.clone());
        planned.push(PlannedVerificationCommand {
            command,
            satisfied_by: if action == PlannedAction::Reuse {
                PlannedSatisfaction::ReusedReceipt
            } else {
                PlannedSatisfaction::Execution
            },
            action,
            state,
            reason,
            binding_mismatches,
            receipt_id,
        });
    }
    Ok(VerificationExecutionPlan {
        commands: planned,
        planning_elapsed_ms: started.elapsed().as_millis(),
    })
}

pub fn execute_bounded(
    commands: Vec<VerificationCommand>,
    max_workers: usize,
) -> Result<VerificationReceipt, ExecutionError> {
    let now_epoch_seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| i64::try_from(duration.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0);
    execute_bounded_at(commands, max_workers, now_epoch_seconds)
}

pub fn execute_bounded_at(
    commands: Vec<VerificationCommand>,
    max_workers: usize,
    now_epoch_seconds: i64,
) -> Result<VerificationReceipt, ExecutionError> {
    if max_workers == 0 {
        return Err(ExecutionError::InvalidWorkerCount);
    }
    let plan = plan_verification_commands(commands, now_epoch_seconds)?;
    execute_verification_plan_bounded_with_budget_at(
        plan,
        max_workers,
        max_workers,
        now_epoch_seconds,
    )
}

pub fn execute_bounded_with_process_observer<F>(
    commands: Vec<VerificationCommand>,
    max_workers: usize,
    observer: F,
) -> Result<VerificationReceipt, ExecutionError>
where
    F: Fn(&str, u32, bool) -> Result<(), String> + Send + Sync + 'static,
{
    if max_workers == 0 {
        return Err(ExecutionError::InvalidWorkerCount);
    }
    let now_epoch_seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| i64::try_from(duration.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0);
    let plan = plan_verification_commands(commands, now_epoch_seconds)?;
    execute_verification_plan_bounded_with_observer_at(
        plan,
        max_workers,
        max_workers,
        now_epoch_seconds,
        Some(Arc::new(observer)),
        None,
        None,
    )
}

pub type ProcessAdmissionCheck =
    Arc<dyn Fn(&str, &mut dyn FnMut() -> Result<(), String>) -> Result<(), String> + Send + Sync>;

pub type ProcessStartGate = Arc<
    dyn Fn(&str, &mut dyn FnMut() -> Result<Child, String>) -> Result<Child, String> + Send + Sync,
>;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SupervisorCleanupContext {
    repository_root: PathBuf,
    work_item_id: String,
    execution_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct TaskOutputCaptureConfig {
    directory: PathBuf,
    max_total_bytes: u64,
    max_bytes_per_command: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SupervisorTaskOutputCapture {
    directory: PathBuf,
    max_bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerificationSupervisorLaunch {
    executable: PathBuf,
    arguments: Vec<String>,
    cleanup_context: Option<SupervisorCleanupContext>,
    task_output_capture: Option<TaskOutputCaptureConfig>,
    #[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
    extra_environment: Vec<(std::ffi::OsString, std::ffi::OsString)>,
}

impl VerificationSupervisorLaunch {
    pub fn new(executable: impl Into<PathBuf>, arguments: Vec<String>) -> Self {
        Self {
            executable: executable.into(),
            arguments,
            cleanup_context: None,
            task_output_capture: None,
            #[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
            extra_environment: Vec::new(),
        }
    }

    pub fn for_current_executable(arguments: Vec<String>) -> std::io::Result<Self> {
        #[cfg(target_os = "linux")]
        let executable = PathBuf::from("/proc/self/exe");
        #[cfg(not(target_os = "linux"))]
        let executable = std::env::current_exe()?;
        Ok(Self::new(executable, arguments))
    }

    pub fn with_process_cleanup_context(
        mut self,
        repository_root: PathBuf,
        work_item_id: String,
        execution_id: String,
    ) -> Self {
        self.cleanup_context = Some(SupervisorCleanupContext {
            repository_root,
            work_item_id,
            execution_id,
        });
        self
    }

    pub fn with_task_output_capture(
        mut self,
        directory: impl Into<PathBuf>,
        max_total_bytes: u64,
    ) -> Self {
        self.task_output_capture = Some(TaskOutputCaptureConfig {
            directory: directory.into(),
            max_total_bytes,
            max_bytes_per_command: None,
        });
        self
    }

    #[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
    fn test_harness(executable: impl Into<PathBuf>, arguments: Vec<String>) -> Self {
        let mut launch = Self::new(executable, arguments);
        launch
            .extra_environment
            .push(("AI_COCKPIT_VERIFICATION_SUPERVISOR_TEST".into(), "1".into()));
        launch
    }

    #[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
    fn with_test_environment(mut self, key: &str, value: impl Into<std::ffi::OsString>) -> Self {
        self.extra_environment.push((key.into(), value.into()));
        self
    }
}

pub fn execute_bounded_with_process_observer_and_start_gate<O>(
    commands: Vec<VerificationCommand>,
    max_workers: usize,
    observer: O,
    start_gate: ProcessStartGate,
) -> Result<VerificationReceipt, ExecutionError>
where
    O: Fn(&str, u32, bool) -> Result<(), String> + Send + Sync + 'static,
{
    if max_workers == 0 {
        return Err(ExecutionError::InvalidWorkerCount);
    }
    let now_epoch_seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| i64::try_from(duration.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0);
    let plan = plan_verification_commands(commands, now_epoch_seconds)?;
    execute_verification_plan_bounded_with_observer_at(
        plan,
        max_workers,
        max_workers,
        now_epoch_seconds,
        Some(Arc::new(observer)),
        Some(start_gate),
        None,
    )
}

pub fn execute_bounded_with_process_observer_and_start_gate_supervised<O>(
    commands: Vec<VerificationCommand>,
    max_workers: usize,
    observer: O,
    start_gate: ProcessStartGate,
    supervisor: VerificationSupervisorLaunch,
) -> Result<VerificationReceipt, ExecutionError>
where
    O: Fn(&str, u32, bool) -> Result<(), String> + Send + Sync + 'static,
{
    if max_workers == 0 {
        return Err(ExecutionError::InvalidWorkerCount);
    }
    let now_epoch_seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| i64::try_from(duration.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0);
    let plan = plan_verification_commands(commands, now_epoch_seconds)?;
    execute_verification_plan_bounded_with_observer_at(
        plan,
        max_workers,
        max_workers,
        now_epoch_seconds,
        Some(Arc::new(observer)),
        Some(start_gate),
        Some(supervisor),
    )
}

pub fn execute_bounded_with_resource_budget(
    commands: Vec<VerificationCommand>,
    max_workers: usize,
    max_resource_units: usize,
) -> Result<VerificationReceipt, ExecutionError> {
    let now_epoch_seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| i64::try_from(duration.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0);
    execute_bounded_with_resource_budget_at(
        commands,
        max_workers,
        max_resource_units,
        now_epoch_seconds,
    )
}

pub fn execute_bounded_with_resource_budget_at(
    commands: Vec<VerificationCommand>,
    max_workers: usize,
    max_resource_units: usize,
    now_epoch_seconds: i64,
) -> Result<VerificationReceipt, ExecutionError> {
    if max_workers == 0 {
        return Err(ExecutionError::InvalidWorkerCount);
    }
    if max_resource_units == 0 {
        return Err(ExecutionError::InvalidResourceBudget);
    }
    for command in &commands {
        if command.resource_weight == 0 {
            return Err(ExecutionError::CommandExceedsResourceBudget(
                command.id.clone(),
            ));
        }
        if command.resource_weight > max_resource_units {
            return Err(ExecutionError::CommandExceedsResourceBudget(
                command.id.clone(),
            ));
        }
    }
    let plan = plan_verification_commands(commands, now_epoch_seconds)?;
    execute_verification_plan_bounded_with_budget_at(
        plan,
        max_workers,
        max_resource_units,
        now_epoch_seconds,
    )
}

pub fn execute_verification_plan_bounded(
    plan: VerificationExecutionPlan,
    max_workers: usize,
) -> Result<VerificationReceipt, ExecutionError> {
    let now_epoch_seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| i64::try_from(duration.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0);
    execute_verification_plan_bounded_with_budget_at(
        plan,
        max_workers,
        max_workers,
        now_epoch_seconds,
    )
}

fn execute_verification_plan_bounded_with_budget_at(
    plan: VerificationExecutionPlan,
    max_workers: usize,
    max_resource_units: usize,
    now_epoch_seconds: i64,
) -> Result<VerificationReceipt, ExecutionError> {
    execute_verification_plan_bounded_with_observer_at(
        plan,
        max_workers,
        max_resource_units,
        now_epoch_seconds,
        None,
        None,
        None,
    )
}

type ProcessObserver = Arc<dyn Fn(&str, u32, bool) -> Result<(), String> + Send + Sync>;

fn execute_verification_plan_bounded_with_observer_at(
    plan: VerificationExecutionPlan,
    max_workers: usize,
    max_resource_units: usize,
    now_epoch_seconds: i64,
    process_observer: Option<ProcessObserver>,
    process_start_gate: Option<ProcessStartGate>,
    process_supervisor: Option<VerificationSupervisorLaunch>,
) -> Result<VerificationReceipt, ExecutionError> {
    if max_workers == 0 {
        return Err(ExecutionError::InvalidWorkerCount);
    }
    if max_resource_units == 0 {
        return Err(ExecutionError::InvalidResourceBudget);
    }
    let started = Instant::now();
    let planning_elapsed_ms = plan.planning_elapsed_ms;
    let planned_count = plan.commands.len();
    let result_plan = plan.commands.clone();
    let mut process_supervisor = process_supervisor;
    if let Some(capture) = process_supervisor
        .as_mut()
        .and_then(|supervisor| supervisor.task_output_capture.as_mut())
    {
        if capture.max_total_bytes == 0 || capture.max_total_bytes > MAX_TASK_OUTPUT_CAPTURE_BYTES {
            return Err(ExecutionError::InvalidTaskOutputCaptureBudget);
        }
        if result_plan
            .iter()
            .any(|entry| entry.action == PlannedAction::Reuse)
        {
            return Err(ExecutionError::TaskOutputCaptureCannotReuse);
        }
        let executing_count = result_plan
            .iter()
            .filter(|entry| entry.action == PlannedAction::Execute)
            .count();
        if executing_count > 0 {
            let per_command = capture.max_total_bytes / executing_count as u64;
            if per_command == 0 {
                return Err(ExecutionError::InvalidTaskOutputCaptureBudget);
            }
            capture.max_bytes_per_command = Some(per_command);
        }
    }
    for entry in &result_plan {
        validate_timeout_seconds(entry.command.timeout_seconds, &entry.command.id)?;
    }
    let timeout_seconds = common_timeout_seconds(&result_plan);
    let nodes_reused = plan
        .commands
        .iter()
        .filter(|entry| entry.action == PlannedAction::Reuse)
        .count();
    let rerun_stale = plan
        .commands
        .iter()
        .filter(|entry| {
            entry.action == PlannedAction::Execute && entry.state == PlannedState::Stale
        })
        .count();
    let rerun_unknown = plan
        .commands
        .iter()
        .filter(|entry| {
            entry.action == PlannedAction::Execute && entry.state == PlannedState::Unknown
        })
        .count();
    let protected_nodes_skipped = plan
        .commands
        .iter()
        .filter(|entry| entry.command.is_protected() && entry.action == PlannedAction::Reuse)
        .count();

    let commands = plan
        .commands
        .into_iter()
        .filter_map(|entry| (entry.action == PlannedAction::Execute).then_some(entry.command))
        .collect::<Vec<_>>();
    for command in &commands {
        if command.resource_weight == 0 || command.resource_weight > max_resource_units {
            return Err(ExecutionError::CommandExceedsResourceBudget(
                command.id.clone(),
            ));
        }
    }
    let has_execution = !commands.is_empty();
    let worker_count = max_workers.min(commands.len().max(1));
    let scheduler = Arc::new((
        Mutex::new(SchedulerState::new(commands, max_resource_units)),
        Condvar::new(),
    ));
    let mut workers = Vec::with_capacity(worker_count);
    for _ in 0..worker_count {
        let scheduler = Arc::clone(&scheduler);
        let process_observer = process_observer.clone();
        let process_start_gate = process_start_gate.clone();
        let process_supervisor = process_supervisor.clone();
        workers.push(std::thread::spawn(move || -> Result<(), ExecutionError> {
            loop {
                let command = {
                    let (lock, ready) = &*scheduler;
                    let mut state = lock.lock().map_err(|_| ExecutionError::WorkerPoisoned)?;
                    loop {
                        if let Some(command) = state.take_ready() {
                            break Some(command);
                        }
                        if state.completed == state.total {
                            break None;
                        }
                        state = ready
                            .wait(state)
                            .map_err(|_| ExecutionError::WorkerPoisoned)?;
                    }
                };
                let Some(command) = command else {
                    return Ok(());
                };
                let outcome = execute_captured_with_supervisor(
                    &command,
                    process_observer.as_ref(),
                    process_start_gate.as_ref(),
                    process_supervisor.as_ref(),
                );
                let (lock, ready) = &*scheduler;
                let mut state = lock.lock().map_err(|_| ExecutionError::WorkerPoisoned)?;
                state.complete(
                    &command.id,
                    command.is_protected(),
                    command.resource_weight,
                    outcome,
                );
                ready.notify_all();
            }
        }));
    }
    for worker in workers {
        worker
            .join()
            .map_err(|_| ExecutionError::WorkerPoisoned)??;
    }
    let metrics = scheduler
        .0
        .lock()
        .map_err(|_| ExecutionError::WorkerPoisoned)?
        .metrics
        .clone();
    let execution_elapsed_ms = if !has_execution {
        0
    } else {
        started.elapsed().as_millis()
    };
    let mut results = Vec::with_capacity(result_plan.len());
    let mut execution_records = Vec::new();
    let mut receipt_candidates = Vec::new();
    for entry in result_plan {
        let reused = entry.action == PlannedAction::Reuse;
        let outcome = metrics.outcomes.get(&entry.command.id);
        if !reused && let Some(outcome) = outcome {
            execution_records.push(VerificationExecutionRecord {
                node_id: entry.command.id.clone(),
                command_digest: entry.command.command_digest(),
                timeout_seconds: outcome.timeout_seconds,
                deadline_ms: outcome.deadline_ms,
                spawned: outcome.spawned,
                passed: outcome.passed,
                command_result: (cfg!(target_os = "macos") || outcome.cleanup_uncertain.is_some())
                    .then(|| observed_command_result(outcome)),
                unmanaged_descendants_unproved: cfg!(target_os = "macos") && outcome.spawned,
                cleanup_uncertainty: outcome.cleanup_uncertain.clone(),
                exit_code: outcome.exit_code,
                termination_signal: outcome.termination_signal,
                stdout_hex: encode_hex(&outcome.stdout),
                stderr_hex: encode_hex(&outcome.stderr),
                stdout_truncated: outcome.stdout_truncated,
                stderr_truncated: outcome.stderr_truncated,
                timed_out: outcome.timed_out,
                elapsed_ms: outcome.elapsed_ms,
                task_output_capture: outcome.task_output_capture.clone(),
            });
        }
        let mut receipt_id = reused.then_some(entry.receipt_id).flatten();
        if !reused
            && entry.command.reuse_policy == VerificationReusePolicy::Reusable
            && !cfg!(target_os = "macos")
            && outcome.is_some_and(|outcome| outcome.passed && !outcome.output_truncated)
            && let (Some(candidate), Some(output_digest)) = (
                entry.command.reuse_candidate.as_ref(),
                outcome.and_then(|outcome| outcome.output_digest.as_deref()),
            )
        {
            let mut context = candidate.current_context.clone();
            context.command_digest = entry.command.command_digest();
            if let Ok(receipt) = ReusableReceipt::new(
                &entry.command.id,
                true,
                context,
                output_digest,
                now_epoch_seconds,
                now_epoch_seconds.saturating_add(REUSABLE_RECEIPT_TTL_SECONDS),
            ) {
                receipt_id = Some(receipt.receipt_id.clone());
                receipt_candidates.push(receipt);
            }
        }
        results.push(VerificationResult {
            node_id: entry.command.id.clone(),
            passed: reused || outcome.is_some_and(|outcome| outcome.passed),
            reused,
            protected: entry.command.is_protected(),
            action: entry.action,
            state: entry.state,
            reason: entry.reason.code().into(),
            receipt_id,
            output_digest: outcome.and_then(|outcome| outcome.output_digest.clone()),
            output_truncated: outcome.is_some_and(|outcome| outcome.output_truncated),
            timed_out: outcome.is_some_and(|outcome| outcome.timed_out),
            satisfied_by: entry.satisfied_by,
        });
    }
    execution_records.sort_by(|left, right| left.node_id.cmp(&right.node_id));
    Ok(VerificationReceipt {
        work_item_id: None,
        repository_id: None,
        runtime_version: None,
        runtime_digest: None,
        timeout_seconds,
        results,
        execution_records,
        receipt_candidates,
        nodes_planned: planned_count,
        nodes_executed: metrics.nodes_executed,
        nodes_reused,
        rerun_stale,
        rerun_unknown,
        protected_nodes_executed: metrics.protected_nodes_executed,
        protected_nodes_skipped,
        planning_elapsed_ms,
        execution_elapsed_ms,
        processes_spawned: metrics.processes_spawned,
        max_concurrent_processes: metrics.max_concurrent_processes,
        process_spawn_failures: metrics.process_spawn_failures,
        git_calls: 0,
        files_read: 0,
        files_hashed: 0,
        elapsed_ms: planning_elapsed_ms.saturating_add(execution_elapsed_ms),
        passed: metrics.passed && protected_nodes_skipped == 0,
        plan_receipt: None,
        cost_observation: None,
    })
}

fn classify_command(
    command: &VerificationCommand,
    now_epoch_seconds: i64,
) -> (PlannedAction, PlannedState, PlannedReason, Option<String>) {
    if matches!(&command.reuse_policy, VerificationReusePolicy::Protected(_)) {
        return (
            PlannedAction::Execute,
            PlannedState::Unknown,
            PlannedReason::Evidence(ReuseReason::ProtectedNode),
            None,
        );
    }
    if command.reuse_policy == VerificationReusePolicy::NeverReuse {
        return (
            PlannedAction::Execute,
            PlannedState::NotApplicable,
            PlannedReason::ReuseNotConfigured,
            None,
        );
    }
    let Some(candidate) = &command.reuse_candidate else {
        return (
            PlannedAction::Execute,
            PlannedState::Unknown,
            PlannedReason::Evidence(ReuseReason::EvidenceMissing),
            None,
        );
    };
    let mut current_context = candidate.current_context.clone();
    current_context.command_digest = command.command_digest();
    let decision = decide_reuse(
        candidate.receipt.as_ref(),
        &current_context,
        &command.id,
        now_epoch_seconds,
        false,
    );
    let receipt_id = candidate
        .receipt
        .as_ref()
        .map(|receipt| receipt.receipt_id.clone());
    (
        match decision.action {
            ReuseAction::Reuse => PlannedAction::Reuse,
            ReuseAction::Execute => PlannedAction::Execute,
        },
        match decision.state {
            ReuseState::Fresh => PlannedState::Fresh,
            ReuseState::Stale => PlannedState::Stale,
            ReuseState::Unknown => PlannedState::Unknown,
        },
        PlannedReason::Evidence(decision.reason),
        receipt_id,
    )
}

fn binding_mismatch_fields(command: &VerificationCommand) -> Vec<String> {
    let Some(candidate) = &command.reuse_candidate else {
        return Vec::new();
    };
    let Some(receipt) = &candidate.receipt else {
        return Vec::new();
    };
    let mut current = candidate.current_context.clone();
    current.command_digest = command.command_digest();
    let recorded = &receipt.context;
    [
        (
            "contentDigest",
            recorded.content_digest != current.content_digest,
        ),
        (
            "diff.baseCommit",
            recorded.diff.base_commit != current.diff.base_commit,
        ),
        (
            "diff.headCommit",
            recorded.diff.head_commit != current.diff.head_commit,
        ),
        (
            "diff.changedPathsDigest",
            recorded.diff.changed_paths_digest != current.diff.changed_paths_digest,
        ),
        (
            "environmentDigest",
            recorded.environment_digest != current.environment_digest,
        ),
        (
            "commandDigest",
            recorded.command_digest != current.command_digest,
        ),
        ("scopeDigest", recorded.scope_digest != current.scope_digest),
        (
            "governanceDigest",
            recorded.governance_digest != current.governance_digest,
        ),
        (
            "toolchainDigest",
            recorded.toolchain_digest != current.toolchain_digest,
        ),
        (
            "policyDigest",
            recorded.policy_digest != current.policy_digest,
        ),
        (
            "profileDigest",
            recorded.profile_digest != current.profile_digest,
        ),
        ("stage", recorded.stage != current.stage),
        ("runner", recorded.runner != current.runner),
    ]
    .into_iter()
    .filter_map(|(field, differs)| differs.then_some(field.to_owned()))
    .collect()
}

fn encode_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut encoded = String::with_capacity(bytes.len().saturating_mul(2));
    for byte in bytes {
        encoded.push(HEX[(byte >> 4) as usize] as char);
        encoded.push(HEX[(byte & 0x0f) as usize] as char);
    }
    encoded
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct ExecutionOutcome {
    spawned: bool,
    passed: bool,
    exit_code: Option<i32>,
    termination_signal: Option<i32>,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
    stdout_truncated: bool,
    stderr_truncated: bool,
    output_digest: Option<String>,
    output_truncated: bool,
    timed_out: bool,
    elapsed_ms: u128,
    timeout_seconds: u64,
    deadline_ms: u128,
    cleanup_uncertain: Option<CleanupUncertainty>,
    task_output_capture: Option<TaskOutputCaptureRecord>,
}

fn observed_command_result(outcome: &ExecutionOutcome) -> ObservedCommandResult {
    if !outcome.spawned || outcome.timed_out {
        return ObservedCommandResult::Unknown;
    }
    if outcome.termination_signal.is_some() || outcome.exit_code.is_some_and(|code| code != 0) {
        return ObservedCommandResult::Failed;
    }
    if outcome.exit_code == Some(0) {
        return ObservedCommandResult::Succeeded;
    }
    ObservedCommandResult::Unknown
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CleanupUncertainty {
    pub phase: String,
    pub reason: String,
    pub remaining_pids: Vec<u32>,
    pub remaining_pids_truncated: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct VerificationSupervisorOutcomeWire {
    spawned: bool,
    passed: bool,
    exit_code: Option<i32>,
    termination_signal: Option<i32>,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
    stdout_truncated: bool,
    stderr_truncated: bool,
    output_digest: Option<String>,
    output_truncated: bool,
    timed_out: bool,
    elapsed_ms: String,
    timeout_seconds: u64,
    deadline_ms: String,
    cleanup_uncertain: Option<CleanupUncertainty>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    task_output_capture: Option<TaskOutputCaptureRecord>,
}

impl VerificationSupervisorOutcomeWire {
    #[cfg(unix)]
    fn owner_retained(&self) -> bool {
        !self.passed
            && self.exit_code.is_none()
            && self.cleanup_uncertain.as_ref().is_some_and(|uncertainty| {
                uncertainty.phase.contains("owner_retained_pending_cleanup")
            })
    }
}

impl From<ExecutionOutcome> for VerificationSupervisorOutcomeWire {
    fn from(outcome: ExecutionOutcome) -> Self {
        Self {
            spawned: outcome.spawned,
            passed: outcome.passed,
            exit_code: outcome.exit_code,
            termination_signal: outcome.termination_signal,
            stdout: outcome.stdout,
            stderr: outcome.stderr,
            stdout_truncated: outcome.stdout_truncated,
            stderr_truncated: outcome.stderr_truncated,
            output_digest: outcome.output_digest,
            output_truncated: outcome.output_truncated,
            timed_out: outcome.timed_out,
            elapsed_ms: outcome.elapsed_ms.to_string(),
            timeout_seconds: outcome.timeout_seconds,
            deadline_ms: outcome.deadline_ms.to_string(),
            cleanup_uncertain: outcome.cleanup_uncertain,
            task_output_capture: outcome.task_output_capture,
        }
    }
}

impl TryFrom<VerificationSupervisorOutcomeWire> for ExecutionOutcome {
    type Error = String;

    fn try_from(wire: VerificationSupervisorOutcomeWire) -> Result<Self, Self::Error> {
        if let Some(capture) = wire.task_output_capture.as_ref() {
            validate_task_output_capture_record(capture)?;
            if wire.passed && !capture.complete {
                return Err(
                    "verification supervisor passed with an incomplete task output capture".into(),
                );
            }
        }
        if wire.passed
            && (!wire.spawned
                || wire.cleanup_uncertain.is_some()
                || wire.timed_out
                || wire.exit_code != Some(0)
                || wire.termination_signal.is_some())
        {
            return Err(
                "verification supervisor outcome contradicts its spawn/cleanup/exit/timeout state"
                    .into(),
            );
        }
        Ok(Self {
            spawned: wire.spawned,
            passed: wire.passed,
            exit_code: wire.exit_code,
            termination_signal: wire.termination_signal,
            stdout: wire.stdout,
            stderr: wire.stderr,
            stdout_truncated: wire.stdout_truncated,
            stderr_truncated: wire.stderr_truncated,
            output_digest: wire.output_digest,
            output_truncated: wire.output_truncated,
            timed_out: wire.timed_out,
            elapsed_ms: parse_supervisor_u128("elapsed_ms", &wire.elapsed_ms)?,
            timeout_seconds: wire.timeout_seconds,
            deadline_ms: parse_supervisor_u128("deadline_ms", &wire.deadline_ms)?,
            cleanup_uncertain: wire.cleanup_uncertain,
            task_output_capture: wire.task_output_capture,
        })
    }
}

fn parse_supervisor_u128(field: &str, value: &str) -> Result<u128, String> {
    if value.is_empty()
        || !value.bytes().all(|byte| byte.is_ascii_digit())
        || (value.len() > 1 && value.starts_with('0'))
    {
        return Err(format!(
            "verification supervisor {field} must be a canonical unsigned decimal string"
        ));
    }
    value
        .parse::<u128>()
        .map_err(|_| format!("verification supervisor {field} exceeds the supported u128 range"))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct VerificationSupervisorRequest {
    schema_version: u32,
    command_id: String,
    program: String,
    args: Vec<String>,
    current_dir: Option<SupervisorOsString>,
    environment: Vec<(SupervisorOsString, SupervisorOsString)>,
    clear_environment: bool,
    timeout_seconds: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    precise_timeout: Option<Duration>,
    #[serde(default)]
    cleanup_context: Option<SupervisorCleanupContext>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    task_output_capture: Option<SupervisorTaskOutputCapture>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(transparent)]
struct SupervisorOsString(Vec<u32>);

impl SupervisorOsString {
    fn from_os(value: &std::ffi::OsStr) -> Self {
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            Self(
                value
                    .as_bytes()
                    .iter()
                    .map(|byte| u32::from(*byte))
                    .collect(),
            )
        }
        #[cfg(windows)]
        {
            use std::os::windows::ffi::OsStrExt;
            Self(value.encode_wide().map(u32::from).collect())
        }
        #[cfg(not(any(unix, windows)))]
        {
            Self(
                value
                    .to_string_lossy()
                    .encode_utf16()
                    .map(u32::from)
                    .collect(),
            )
        }
    }

    fn into_os(self) -> Result<std::ffi::OsString, String> {
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStringExt;
            let bytes = self
                .0
                .into_iter()
                .map(|unit| u8::try_from(unit).map_err(|_| "invalid Unix OS string byte"))
                .collect::<Result<Vec<_>, _>>()?;
            Ok(std::ffi::OsString::from_vec(bytes))
        }
        #[cfg(windows)]
        {
            use std::os::windows::ffi::OsStringExt;
            let units = self
                .0
                .into_iter()
                .map(|unit| u16::try_from(unit).map_err(|_| "invalid Windows OS string unit"))
                .collect::<Result<Vec<_>, _>>()?;
            Ok(std::ffi::OsString::from_wide(&units))
        }
        #[cfg(not(any(unix, windows)))]
        {
            let units = self
                .0
                .into_iter()
                .map(|unit| u16::try_from(unit).map_err(|_| "invalid OS string unit"))
                .collect::<Result<Vec<_>, _>>()?;
            Ok(std::ffi::OsString::from(String::from_utf16_lossy(&units)))
        }
    }
}

impl VerificationSupervisorRequest {
    fn from_command(
        command: &VerificationCommand,
        cleanup_context: Option<SupervisorCleanupContext>,
        task_output_capture: Option<SupervisorTaskOutputCapture>,
    ) -> Self {
        Self {
            schema_version: 1,
            command_id: command.id.clone(),
            program: command.program.clone(),
            args: command.args.clone(),
            current_dir: command
                .current_dir
                .as_ref()
                .map(|path| SupervisorOsString::from_os(path.as_os_str())),
            environment: command
                .environment
                .iter()
                .map(|(key, value)| {
                    (
                        SupervisorOsString::from_os(key),
                        SupervisorOsString::from_os(value),
                    )
                })
                .collect(),
            clear_environment: command.clear_environment,
            timeout_seconds: command.timeout_seconds,
            precise_timeout: command.precise_timeout,
            cleanup_context,
            task_output_capture,
        }
    }

    fn to_command(&self) -> Result<VerificationCommand, String> {
        if self.schema_version != 1 {
            return Err("unsupported verification supervisor request schema".into());
        }
        if self.command_id.is_empty() || self.program.is_empty() {
            return Err("verification supervisor command identity is empty".into());
        }
        validate_timeout_seconds(self.timeout_seconds, &self.command_id)
            .map_err(|error| error.to_string())?;
        let current_dir = self
            .current_dir
            .clone()
            .map(SupervisorOsString::into_os)
            .transpose()?
            .map(PathBuf::from);
        let environment = self
            .environment
            .clone()
            .into_iter()
            .map(|(key, value)| Ok((key.into_os()?, value.into_os()?)))
            .collect::<Result<Vec<_>, String>>()?;
        let mut command = VerificationCommand::new(
            &self.command_id,
            &self.program,
            self.args.clone(),
            VerificationReusePolicy::NeverReuse,
        )
        .with_environment(environment)
        .with_timeout_seconds(self.timeout_seconds);
        command.current_dir = current_dir;
        command.clear_environment = self.clear_environment;
        if let Some(timeout) = self.precise_timeout {
            command = command.with_nonreusable_timeout(timeout)?;
            if command.timeout_seconds != self.timeout_seconds {
                return Err("precise timeout does not match its whole-second ceiling".into());
            }
        }
        Ok(command)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "messageType", rename_all = "camelCase", deny_unknown_fields)]
enum VerificationSupervisorMessage {
    Started {
        process_id: Option<u32>,
        error: Option<String>,
    },
    Outcome {
        outcome: Box<VerificationSupervisorOutcomeWire>,
    },
    Error {
        message: String,
    },
}

#[cfg(unix)]
type VerificationSupervisorReader = ();
#[cfg(not(unix))]
type VerificationSupervisorReader = std::thread::JoinHandle<()>;

enum VerificationSupervisorMessages {
    #[cfg(any(test, not(unix)))]
    Channel(mpsc::Receiver<Result<VerificationSupervisorMessage, String>>),
    #[cfg(unix)]
    Pipe(std::cell::RefCell<UnixSupervisorMessagePipe>),
}

impl VerificationSupervisorMessages {
    #[cfg(any(test, not(unix)))]
    fn from_channel(
        receiver: mpsc::Receiver<Result<VerificationSupervisorMessage, String>>,
    ) -> Self {
        Self::Channel(receiver)
    }

    fn recv_timeout(
        &self,
        timeout: Duration,
    ) -> Result<Result<VerificationSupervisorMessage, String>, mpsc::RecvTimeoutError> {
        match self {
            #[cfg(any(test, not(unix)))]
            Self::Channel(receiver) => receiver.recv_timeout(timeout),
            #[cfg(unix)]
            Self::Pipe(pipe) => pipe.borrow_mut().receive_until(Instant::now() + timeout),
        }
    }

    #[cfg(unix)]
    fn pump(&self) -> Result<(), String> {
        match self {
            #[cfg(any(test, not(unix)))]
            Self::Channel(_) => Ok(()),
            #[cfg(unix)]
            Self::Pipe(pipe) => pipe.borrow_mut().pump(),
        }
    }

    #[cfg(unix)]
    fn terminal_seen(&self) -> bool {
        match self {
            #[cfg(any(test, not(unix)))]
            Self::Channel(_) => false,
            #[cfg(unix)]
            Self::Pipe(pipe) => pipe.borrow().terminal,
        }
    }

    #[cfg(unix)]
    fn owner_retained(&self) -> bool {
        match self {
            #[cfg(any(test, not(unix)))]
            Self::Channel(_) => false,
            Self::Pipe(pipe) => pipe.borrow().pending.iter().any(|message| {
                matches!(message, VerificationSupervisorMessage::Outcome { outcome } if outcome.owner_retained())
            }),
        }
    }

    #[cfg(unix)]
    fn completed_naturally(&self) -> bool {
        match self {
            #[cfg(any(test, not(unix)))]
            Self::Channel(_) => false,
            #[cfg(unix)]
            Self::Pipe(pipe) => {
                let pipe = pipe.borrow();
                pipe.terminal && pipe.eof && pipe.failure.is_none()
            }
        }
    }
}

#[cfg(unix)]
struct UnixSupervisorMessagePipe {
    reader: supervisor_pipe::FrameReader<std::process::ChildStderr>,
    pending: VecDeque<VerificationSupervisorMessage>,
    started: bool,
    terminal: bool,
    eof: bool,
    failure: Option<String>,
}

#[cfg(unix)]
impl UnixSupervisorMessagePipe {
    fn new(stream: std::process::ChildStderr) -> Result<Self, String> {
        Ok(Self {
            reader: supervisor_pipe::FrameReader::new(
                stream,
                MAX_SUPERVISOR_RESPONSE_BYTES,
                MAX_SUPERVISOR_RESPONSE_BYTES,
            )
            .map_err(|error| format!("initialize supervisor message pipe: {error}"))?,
            pending: VecDeque::new(),
            started: false,
            terminal: false,
            eof: false,
            failure: None,
        })
    }

    fn fail(&mut self, reason: String) -> Result<(), String> {
        let reason = self
            .pending
            .iter()
            .find_map(|message| match message {
                VerificationSupervisorMessage::Started {
                    error: Some(error), ..
                } => Some(format!("{error}; {reason}")),
                _ => None,
            })
            .unwrap_or(reason);
        let failure = self.failure.get_or_insert(reason).clone();
        self.pending.clear();
        Err(failure)
    }

    fn pump(&mut self) -> Result<(), String> {
        if let Some(error) = &self.failure {
            return Err(error.clone());
        }
        if let Err(error) = self.reader.pump() {
            return self.fail(format!("read verification supervisor message: {error}"));
        }
        while let Some(frame) = self.reader.pop_frame() {
            if self.terminal {
                return self.fail(
                    "verification supervisor emitted data after its terminal message".into(),
                );
            }
            let message = match serde_json::from_slice::<VerificationSupervisorMessage>(&frame) {
                Ok(message) => message,
                Err(error) => {
                    return self.fail(format!("decode verification supervisor message: {error}"));
                }
            };
            match &message {
                VerificationSupervisorMessage::Started { .. } if self.started => {
                    return self.fail("verification supervisor emitted duplicate Started".into());
                }
                VerificationSupervisorMessage::Started { .. } => self.started = true,
                VerificationSupervisorMessage::Outcome { outcome }
                    if !self.started && outcome.spawned && outcome.passed =>
                {
                    return self.fail(
                        "verification supervisor omitted Started for a spawned command".into(),
                    );
                }
                VerificationSupervisorMessage::Outcome { .. }
                | VerificationSupervisorMessage::Error { .. } => self.terminal = true,
            }
            self.pending.push_back(message);
        }
        if self.terminal && self.reader.has_buffered_bytes() {
            return self
                .fail("verification supervisor emitted data after its terminal message".into());
        }
        self.eof = self.reader.eof();
        if self.eof && !self.terminal && self.pending.is_empty() {
            return self.fail("verification supervisor closed before a complete outcome".into());
        }
        Ok(())
    }

    fn receive_until(
        &mut self,
        deadline: Instant,
    ) -> Result<Result<VerificationSupervisorMessage, String>, mpsc::RecvTimeoutError> {
        loop {
            if let Err(error) = self.pump() {
                return Ok(Err(error));
            }
            let natural_eof = self.eof;
            if let Some(message) = self.pending.pop_front_if(|message| {
                matches!(message, VerificationSupervisorMessage::Started { .. })
                    || natural_eof
                    || matches!(message, VerificationSupervisorMessage::Outcome { outcome } if outcome.owner_retained())
            }) {
                return Ok(Ok(message));
            }
            if Instant::now() >= deadline {
                return Err(mpsc::RecvTimeoutError::Timeout);
            }
            if let Err(error) = self.reader.wait_readable_until(deadline) {
                if error.kind() == std::io::ErrorKind::TimedOut {
                    return Err(mpsc::RecvTimeoutError::Timeout);
                }
                let _ = self.fail(format!(
                    "poll verification supervisor message pipe: {error}"
                ));
                return Ok(Err(self.failure.clone().expect("failure stored above")));
            }
        }
    }
}

fn supervisor_message_transport(
    stderr: std::process::ChildStderr,
) -> Result<
    (
        VerificationSupervisorMessages,
        Option<VerificationSupervisorReader>,
    ),
    String,
> {
    #[cfg(unix)]
    {
        Ok((
            VerificationSupervisorMessages::Pipe(std::cell::RefCell::new(
                UnixSupervisorMessagePipe::new(stderr)?,
            )),
            None,
        ))
    }
    #[cfg(not(unix))]
    {
        let (sender, receiver) = mpsc::sync_channel(4);
        let reader = std::thread::Builder::new()
            .name("verification-supervisor-messages".into())
            .spawn(move || read_supervisor_messages(stderr, sender))
            .map_err(|error| format!("start verification supervisor handshake reader: {error}"))?;
        Ok((
            VerificationSupervisorMessages::from_channel(receiver),
            Some(reader),
        ))
    }
}
const CLEANUP_UNCERTAIN_LAUNCH_PREFIX: &str = "__verification_cleanup_uncertain__:";

pub fn run_verification_supervisor_stdio() -> Result<(), String> {
    if cfg!(all(
        unix,
        not(any(target_os = "linux", target_os = "macos"))
    )) {
        return Err(
            "verification subprocess supervision is unsupported on this Unix platform".into(),
        );
    }

    #[cfg(target_os = "linux")]
    initialize_composition_supervisor_backend()?;

    let request_bytes = {
        let stdin = std::io::stdin();
        let input = stdin.lock();
        let mut bytes = Vec::new();
        let count = input
            .take((MAX_SUPERVISOR_REQUEST_BYTES + 1) as u64)
            .read_until(b'\n', &mut bytes)
            .map_err(|error| format!("read verification supervisor request: {error}"))?;
        if count == 0 || bytes.len() > MAX_SUPERVISOR_REQUEST_BYTES || bytes.last() != Some(&b'\n')
        {
            let message = "verification supervisor request is empty, oversized, or unterminated";
            write_supervisor_start_message(None, Some(message))?;
            return Err(message.into());
        }
        bytes.pop();
        bytes
    };
    let request: VerificationSupervisorRequest = match serde_json::from_slice(&request_bytes) {
        Ok(request) => request,
        Err(error) => {
            let message = format!("decode verification supervisor request: {error}");
            write_supervisor_start_message(None, Some(&message))?;
            return Err(message);
        }
    };
    let command = match request.to_command() {
        Ok(command) => command,
        Err(error) => {
            write_supervisor_start_message(None, Some(&error))?;
            return Err(error);
        }
    };

    let cancelled = Arc::new(AtomicBool::new(false));
    let watcher_cancelled = Arc::clone(&cancelled);
    let watcher = std::thread::Builder::new()
        .name("verification-parent-watch".into())
        .spawn(move || {
            let stdin = std::io::stdin();
            let mut input = stdin.lock();
            let mut byte = [0_u8; 1];
            match input.read(&mut byte) {
                Ok(0) => watcher_cancelled.store(true, Ordering::Release),
                Ok(_) | Err(_) => watcher_cancelled.store(true, Ordering::Release),
            }
        })
        .map_err(|error| {
            let message = format!("start verification parent watcher: {error}");
            let _ = write_supervisor_start_message(None, Some(&message));
            message
        })?;
    drop(watcher);

    let mut announce_started = |process_id| write_supervisor_start_message(Some(process_id), None);
    #[cfg(target_os = "macos")]
    let mut retained_child: Option<Child> = None;
    let outcome = execute_captured_inner(
        &command,
        None,
        None,
        Some(&cancelled),
        Some(&mut announce_started),
        request.task_output_capture.as_ref(),
        #[cfg(target_os = "macos")]
        request
            .cleanup_context
            .as_ref()
            .map(|_| &mut retained_child),
        #[cfg(not(target_os = "macos"))]
        None,
    );

    #[cfg(target_os = "macos")]
    let outcome = {
        let mut outcome = outcome;
        let retained_ready = match (request.cleanup_context.as_ref(), retained_child.as_ref()) {
            (Some(context), Some(child)) => {
                prepare_cleanup_mailbox(context, &command.id, child.id()).is_ok()
            }
            _ => false,
        };
        if retained_ready {
            merge_cleanup_uncertainty(
                &mut outcome,
                CleanupUncertainty {
                    phase: "owner_retained_pending_cleanup".into(),
                    reason: "The short-lived supervisor still owns the unreaped direct Child; a bounded WI-local cleanup request may be attempted, but cleanup remains Unknown".into(),
                    remaining_pids: Vec::new(),
                    remaining_pids_truncated: false,
                },
            );
        } else {
            retained_child = None;
        }
        outcome
    };

    #[cfg(target_os = "linux")]
    let outcome = {
        let mut outcome = outcome;
        if let Err(uncertainty) = reap_verification_supervisor_children() {
            outcome.exit_code = None;
            apply_cleanup_uncertainty(&mut outcome, uncertainty);
        }
        outcome
    };

    let response = serde_json::to_vec(&VerificationSupervisorMessage::Outcome {
        outcome: Box::new(outcome.into()),
    })
    .map_err(|error| format!("encode verification supervisor outcome: {error}"))?;
    if response.len() + 1 > MAX_SUPERVISOR_RESPONSE_BYTES {
        return Err("verification supervisor outcome exceeds its byte limit".into());
    }
    let mut stderr = std::io::stderr().lock();
    write_supervisor_outcome_message(&response, &mut stderr)?;
    #[cfg(target_os = "macos")]
    if let (Some(context), Some(mut child)) = (request.cleanup_context.as_ref(), retained_child) {
        serve_cleanup_mailbox(context, &command.id, &mut child);
    }
    Ok(())
}

pub fn process_cleanup_mailbox_path(
    root: &Path,
    work_item_id: &str,
    execution_id: &str,
    node_id: &str,
) -> PathBuf {
    let binding = serde_json::to_vec(&(work_item_id, execution_id, node_id))
        .expect("process cleanup mailbox binding is serializable");
    let digest = Digest::sha256_bytes(&binding).to_string();
    root.join(".ai/locks/process-cleanup")
        .join(digest.trim_start_matches("sha256:"))
}

pub fn request_process_cleanup_from_owner(
    root: &Path,
    work_item_id: &str,
    execution_id: &str,
    node_id: &str,
    process_id: u32,
    timeout: Duration,
) -> Option<serde_json::Value> {
    let mailbox = process_cleanup_mailbox_path(root, work_item_id, execution_id, node_id);
    if std::fs::symlink_metadata(&mailbox)
        .ok()
        .is_none_or(|metadata| !metadata.is_dir() || metadata.file_type().is_symlink())
    {
        return None;
    }
    let binding = serde_json::json!({
        "schemaVersion": 1, "workItemId": work_item_id,
        "executionId": execution_id, "nodeId": node_id,
        "processId": process_id,
    });
    if std::fs::symlink_metadata(mailbox.join("ready.json"))
        .ok()
        .is_none_or(|metadata| !metadata.is_file() || metadata.file_type().is_symlink())
    {
        return None;
    }
    let ready = std::fs::read(mailbox.join("ready.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok());
    if ready.as_ref() != Some(&binding) {
        return None;
    }
    let request_path = mailbox.join("request.json");
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&request_path)
    {
        Ok(mut request) => {
            if request
                .write_all(&serde_json::to_vec(&binding).ok()?)
                .is_err()
                || request.sync_all().is_err()
            {
                return None;
            }
            if std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(mailbox.join("request.ready"))
                .is_err()
            {
                return None;
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            let existing = std::fs::read(&request_path)
                .ok()
                .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok());
            if existing.as_ref() != Some(&binding) {
                return None;
            }
        }
        Err(_) => return None,
    }
    let deadline = Instant::now() + timeout.min(Duration::from_secs(4));
    loop {
        if std::fs::symlink_metadata(mailbox.join("response.json"))
            .ok()
            .is_some_and(|metadata| metadata.file_type().is_symlink())
        {
            return None;
        }
        if let Ok(bytes) = std::fs::read(mailbox.join("response.json"))
            && let Ok(response) = serde_json::from_slice::<serde_json::Value>(&bytes)
        {
            if response["schemaVersion"] == 1
                && response["workItemId"] == work_item_id
                && response["executionId"] == execution_id
                && response["nodeId"] == node_id
                && response["processId"].as_u64() == Some(u64::from(process_id))
                && matches!(
                    response["state"].as_str(),
                    Some("direct_child_reaped" | "unknown")
                )
            {
                return Some(response);
            }
            return None;
        }
        if Instant::now() >= deadline {
            return None;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[cfg(target_os = "macos")]
fn cleanup_mailbox(context: &SupervisorCleanupContext, node_id: &str) -> PathBuf {
    process_cleanup_mailbox_path(
        &context.repository_root,
        &context.work_item_id,
        &context.execution_id,
        node_id,
    )
}

#[cfg(target_os = "macos")]
fn prepare_cleanup_mailbox(
    context: &SupervisorCleanupContext,
    node_id: &str,
    process_id: u32,
) -> std::io::Result<()> {
    let mailbox = cleanup_mailbox(context, node_id);
    let parent = mailbox.parent().expect("mailbox has parent");
    std::fs::create_dir_all(parent)?;
    if std::fs::symlink_metadata(parent)?.file_type().is_symlink() {
        return Err(std::io::Error::other("cleanup mailbox parent is a symlink"));
    }
    std::fs::create_dir(&mailbox)?;
    let ready = serde_json::json!({
        "schemaVersion": 1, "workItemId": context.work_item_id,
        "executionId": context.execution_id, "nodeId": node_id,
        "processId": process_id,
    });
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(mailbox.join("ready.json"))?;
    let bytes = serde_json::to_vec(&ready).map_err(std::io::Error::other)?;
    file.write_all(&bytes)?;
    file.sync_all()
}

#[cfg(target_os = "macos")]
fn serve_cleanup_mailbox(context: &SupervisorCleanupContext, node_id: &str, child: &mut Child) {
    let mailbox = cleanup_mailbox(context, node_id);
    let deadline = Instant::now() + RETAINED_OWNER_DEADLINE;
    let process_id = child.id();
    let result = loop {
        match child.try_wait() {
            Ok(Some(_)) => {
                break (
                    "direct_child_reaped",
                    "owner observed and reaped direct Child",
                );
            }
            Err(_) => break ("unknown", "owner could not observe direct Child"),
            Ok(None) => {}
        }
        if mailbox.join("request.ready").is_file() {
            if std::fs::symlink_metadata(mailbox.join("request.json"))
                .ok()
                .is_none_or(|metadata| !metadata.is_file() || metadata.file_type().is_symlink())
            {
                break ("unknown", "cleanup request is not a regular file");
            }
            let request = std::fs::read(mailbox.join("request.json"))
                .ok()
                .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok());
            let bound = request.as_ref().is_some_and(|request| {
                request["schemaVersion"] == 1
                    && request["workItemId"] == context.work_item_id
                    && request["executionId"] == context.execution_id
                    && request["nodeId"] == node_id
                    && request["processId"].as_u64() == Some(u64::from(process_id))
            });
            if !bound {
                break ("unknown", "cleanup request binding invalid");
            }
            match supervisor_pipe::observe_owned_child_exit(child) {
                Ok(true) => {
                    break match child.wait() {
                        Ok(_) => ("direct_child_reaped", "owner reaped exited direct Child"),
                        Err(_) => ("unknown", "owned direct Child wait failed"),
                    };
                }
                Ok(false) => {}
                Err(_) => break ("unknown", "direct Child ownership could not be confirmed"),
            }
            match (
                mac_expected_child_identity(process_id),
                mac_process_identity(process_id),
            ) {
                (Ok(expected), Ok(current)) if expected == current => {}
                _ => {
                    break (
                        "unknown",
                        "direct Child birth identity could not be confirmed",
                    );
                }
            }
            if child.kill().is_err() {
                break ("unknown", "direct Child termination request failed");
            }
            let reap_deadline = Instant::now() + SUPERVISOR_PROTOCOL_CLOSE_GRACE;
            loop {
                match child.try_wait() {
                    Ok(Some(_)) => break,
                    Ok(None) if Instant::now() < reap_deadline => {
                        std::thread::sleep(Duration::from_millis(10))
                    }
                    _ => break,
                }
            }
            break match child.try_wait() {
                Ok(Some(_)) => (
                    "direct_child_reaped",
                    "owner reaped direct Child after request",
                ),
                _ => (
                    "unknown",
                    "direct Child reap unconfirmed after bounded request",
                ),
            };
        }
        if Instant::now() >= deadline {
            break ("unknown", "short-lived owner deadline expired");
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let response = serde_json::json!({
        "schemaVersion": 1, "workItemId": context.work_item_id,
        "executionId": context.execution_id, "nodeId": node_id,
        "processId": process_id, "state": result.0, "detail": result.1,
        "descendantClosure": "unknown",
    });
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(mailbox.join("response.json"))
        && let Ok(bytes) = serde_json::to_vec(&response)
    {
        let _ = file.write_all(&bytes);
        let _ = file.sync_all();
    }
}

#[cfg(all(test, target_os = "macos"))]
mod retained_owner_cleanup_tests {
    use super::*;

    #[test]
    #[ignore = "requires AI_COCKPIT_TEST_CLI to name the freshly built CLI"]
    fn independent_cli_requests_cleanup_from_real_owner() {
        struct OwnChild(Child);
        impl Drop for OwnChild {
            fn drop(&mut self) {
                if self.0.try_wait().ok().flatten().is_none() {
                    let _ = self.0.kill();
                    let _ = self.0.wait();
                }
            }
        }
        let cli = std::env::var_os("AI_COCKPIT_TEST_CLI").expect("explicit CLI path");
        let root = fixture_root();
        let run = |program: &str, args: &[&str]| {
            let output = Command::new(program)
                .args(args)
                .current_dir(&root)
                .output()
                .expect("fixture command");
            assert!(
                output.status.success(),
                "{program} {args:?}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
        };
        run("git", &["init", "-q"]);
        run("git", &["config", "user.email", "test@example.invalid"]);
        run("git", &["config", "user.name", "Test"]);
        std::fs::write(root.join("README.md"), "owner fixture\n").expect("baseline");
        run("git", &["add", "README.md"]);
        run("git", &["commit", "-qm", "owner fixture"]);
        let cli = cli.to_string_lossy();
        let root_arg = root.to_string_lossy();
        run(&cli, &["attach", "--repo", &root_arg]);
        let wi = "WI-OWNER-CLI";
        run(
            &cli,
            &[
                "start",
                "--repo",
                &root_arg,
                "--id",
                wi,
                "--intent",
                "test owned child cleanup",
                "--goal",
                "reap own child",
                "--scope",
                ".ai/**",
                "--authority",
                "authorized",
            ],
        );
        let execution_id = "execution-one";
        let node_id = "node-one";
        let mut child = Command::new("/bin/sleep")
            .arg("20")
            .spawn()
            .expect("owned child");
        let process_id = child.id();
        let mut unrelated = OwnChild(
            Command::new("/bin/sleep")
                .arg("20")
                .spawn()
                .expect("unrelated child"),
        );
        let context = SupervisorCleanupContext {
            repository_root: root.clone(),
            work_item_id: wi.into(),
            execution_id: execution_id.into(),
        };
        prepare_cleanup_mailbox(&context, node_id, process_id).expect("ready owner mailbox");
        let summary_path = root.join(format!(".ai/work-items/active/{wi}.summary.json"));
        let mut summary: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&summary_path).expect("read Summary"))
                .expect("parse Summary");
        summary["processCleanup"] = serde_json::json!({
            "schemaVersion": 1,
            "entries": [{
                "executionId": execution_id,
                "nodeId": node_id,
                "processId": process_id,
                "identityStrength": "numeric_pid_only",
                "state": "unknown",
                "directChildReaped": false
            }]
        });
        std::fs::write(
            &summary_path,
            serde_json::to_vec_pretty(&summary).expect("encode Summary"),
        )
        .expect("record own fixture process");
        let owner = std::thread::spawn(move || {
            mac_register_spawned_child(&child);
            serve_cleanup_mailbox(&context, node_id, &mut child);
            let reaped = child.try_wait().expect("owned child observation").is_some();
            if !reaped {
                child.kill().expect("stop own fixture child");
                child.wait().expect("reap own fixture child");
            }
            reaped
        });
        let report = Command::new(cli.as_ref())
            .args([
                "work-item",
                "process-cleanup",
                "--repo",
                &root_arg,
                "--id",
                wi,
            ])
            .output()
            .expect("independent cleanup CLI");
        assert!(
            report.status.success(),
            "{}",
            String::from_utf8_lossy(&report.stderr)
        );
        let report: serde_json::Value =
            serde_json::from_slice(&report.stdout).expect("cleanup report");
        let owner_reaped = owner.join().expect("owner completion");
        assert_eq!(report["state"], "direct_children_reaped");
        assert_eq!(report["ownersContacted"], 1);
        assert_eq!(report["descendantClosure"], "unknown");
        assert!(owner_reaped);
        assert!(
            unrelated
                .0
                .try_wait()
                .expect("unrelated observation")
                .is_none()
        );
        std::fs::remove_dir_all(root).expect("remove fixture");
    }

    fn fixture_root() -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "ai-cockpit-retained-owner-{}-{nonce}",
            std::process::id()
        ));
        std::fs::create_dir(&root).expect("fixture root");
        root
    }

    fn context(root: &Path) -> SupervisorCleanupContext {
        SupervisorCleanupContext {
            repository_root: root.to_path_buf(),
            work_item_id: "WI-OWNER-FIXTURE".into(),
            execution_id: "execution-one".into(),
        }
    }

    #[test]
    fn exact_owner_request_reaps_only_its_child() {
        let root = fixture_root();
        let context = context(&root);
        let child = Command::new("/bin/sleep")
            .arg("5")
            .spawn()
            .expect("owned child");
        let child_id = child.id();
        let mut unrelated = Command::new("/bin/sleep")
            .arg("5")
            .spawn()
            .expect("unrelated child");
        prepare_cleanup_mailbox(&context, "node-one", child_id).expect("ready mailbox");
        let owner = std::thread::spawn({
            let context = context.clone();
            move || {
                let mut child = child;
                mac_register_spawned_child(&child);
                serve_cleanup_mailbox(&context, "node-one", &mut child);
                child
            }
        });
        assert!(
            request_process_cleanup_from_owner(
                &root,
                &context.work_item_id,
                &context.execution_id,
                "node-one",
                unrelated.id(),
                Duration::from_millis(50),
            )
            .is_none(),
            "a different process ID is never sent to the owner"
        );
        let response = request_process_cleanup_from_owner(
            &root,
            &context.work_item_id,
            &context.execution_id,
            "node-one",
            child_id,
            Duration::from_secs(4),
        )
        .expect("owner response");
        assert_eq!(response["state"], "direct_child_reaped");
        assert_eq!(response["descendantClosure"], "unknown");
        assert!(
            unrelated
                .try_wait()
                .expect("unrelated observation")
                .is_none()
        );
        let mut reaped = owner.join().expect("owner completion");
        assert!(
            reaped
                .try_wait()
                .expect("owned child observation")
                .is_some()
        );
        unrelated.kill().expect("stop own unrelated fixture");
        unrelated.wait().expect("reap own unrelated fixture");
        std::fs::remove_dir_all(root).expect("remove fixture");
    }

    #[test]
    fn missing_or_unresponsive_owner_is_unknown_and_does_not_signal() {
        let root = fixture_root();
        let context = context(&root);
        let mut child = Command::new("/bin/sleep")
            .arg("5")
            .spawn()
            .expect("owned fixture child");
        let started = Instant::now();
        assert!(
            request_process_cleanup_from_owner(
                &root,
                &context.work_item_id,
                &context.execution_id,
                "node-one",
                child.id(),
                Duration::from_secs(4),
            )
            .is_none()
        );
        assert!(started.elapsed() < Duration::from_secs(1));
        prepare_cleanup_mailbox(&context, "node-one", child.id()).expect("stale ready mailbox");
        assert!(
            request_process_cleanup_from_owner(
                &root,
                &context.work_item_id,
                &context.execution_id,
                "node-one",
                child.id(),
                Duration::from_millis(50),
            )
            .is_none()
        );
        assert!(child.try_wait().expect("fixture observation").is_none());
        child.kill().expect("stop own fixture");
        child.wait().expect("reap own fixture");
        std::fs::remove_dir_all(root).expect("remove fixture");
    }

    #[test]
    fn unregistered_birth_identity_stays_unknown_without_signal() {
        let root = fixture_root();
        let context = context(&root);
        let child = Command::new("/bin/sleep")
            .arg("5")
            .spawn()
            .expect("owned fixture child");
        let process_id = child.id();
        prepare_cleanup_mailbox(&context, "node-one", process_id).expect("ready mailbox");
        let owner = std::thread::spawn({
            let context = context.clone();
            move || {
                let mut child = child;
                serve_cleanup_mailbox(&context, "node-one", &mut child);
                child
            }
        });
        let response = request_process_cleanup_from_owner(
            &root,
            &context.work_item_id,
            &context.execution_id,
            "node-one",
            process_id,
            Duration::from_secs(4),
        )
        .expect("owner response");
        assert_eq!(response["state"], "unknown");
        let mut child = owner.join().expect("owner returns exact handle");
        assert!(child.try_wait().expect("fixture observation").is_none());
        child.kill().expect("stop own fixture");
        child.wait().expect("reap own fixture");
        std::fs::remove_dir_all(root).expect("remove fixture");
    }
}

fn write_supervisor_start_message(
    process_id: Option<u32>,
    error: Option<&str>,
) -> Result<(), String> {
    #[cfg(all(test, target_os = "linux"))]
    if process_id.is_some()
        && std::env::var_os("AI_COCKPIT_VERIFICATION_SUPERVISOR_TEST_FAIL_STARTED").is_some()
    {
        if let Some(marker) = std::env::var_os("AI_COCKPIT_VERIFICATION_SUPERVISOR_TEST_MARKER") {
            let marker = PathBuf::from(marker);
            let deadline = Instant::now() + Duration::from_secs(2);
            while !marker.exists() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        return Err("injected verification supervisor Started channel failure".into());
    }
    let message = VerificationSupervisorMessage::Started {
        process_id,
        error: error.map(str::to_owned),
    };
    let mut stderr = std::io::stderr().lock();
    serde_json::to_writer(&mut stderr, &message)
        .map_err(|error| format!("encode verification supervisor start: {error}"))?;
    stderr
        .write_all(b"\n")
        .and_then(|()| stderr.flush())
        .map_err(|error| format!("write verification supervisor start: {error}"))?;
    #[cfg(all(test, target_os = "macos"))]
    if process_id.is_some()
        && std::env::var_os("AI_COCKPIT_VERIFICATION_SUPERVISOR_TEST_EXIT_AFTER_STARTED").is_some()
    {
        std::process::exit(99);
    }
    Ok(())
}

fn write_supervisor_outcome_message(
    response: &[u8],
    stderr: &mut impl Write,
) -> Result<(), String> {
    #[cfg(all(test, target_os = "linux"))]
    if std::env::var_os("AI_COCKPIT_VERIFICATION_SUPERVISOR_TEST_FAIL_OUTCOME").is_some() {
        return Err("injected verification supervisor Outcome channel failure".into());
    }
    stderr
        .write_all(response)
        .and_then(|()| stderr.write_all(b"\n"))
        .and_then(|()| stderr.flush())
        .map_err(|error| format!("write verification supervisor outcome: {error}"))
}

#[cfg(target_os = "linux")]
fn reap_verification_supervisor_children() -> Result<(), CleanupUncertainty> {
    let leader = std::process::id();
    let deadline = Instant::now() + SUPERVISOR_CLEANUP_GRACE;
    let mut observed = BTreeMap::<libc::pid_t, VerificationProcessIdentity>::new();
    let mut scan_budget = VerificationProcScanBudget::default();
    let mut scan_failure: Option<VerificationChildScanError> = None;
    let mut fatal_failure: Option<(&'static str, String)> = None;
    loop {
        if Instant::now() >= deadline {
            let (phase, reason) = scan_failure
                .as_ref()
                .map(|error| (error.phase, error.reason.as_str()))
                .unwrap_or((
                    "deadline",
                    "verification supervisor child reap exceeded its cleanup deadline",
                ));
            return Err(cleanup_uncertainty(
                phase,
                reason,
                &observed.keys().copied().collect(),
            ));
        }
        let mut status = 0;
        let waited = unsafe { libc::waitpid(-1, &mut status, libc::WNOHANG) };
        let no_waitable_children =
            waited < 0 && std::io::Error::last_os_error().raw_os_error() == Some(libc::ECHILD);
        if waited > 0 {
            observed.remove(&waited);
            continue;
        }
        if waited < 0 && !no_waitable_children {
            let error = std::io::Error::last_os_error();
            if error.raw_os_error() == Some(libc::EINTR) {
                continue;
            }
            fatal_failure = Some((
                "wait_children",
                format!("wait for owned verification child: {error}"),
            ));
        }

        let children =
            match observe_verification_supervisor_children(leader, deadline, &mut scan_budget) {
                Ok(snapshot) => {
                    scan_failure = None;
                    snapshot.children
                }
                Err(error) if error.retryable => {
                    observed.extend(error.observed_children.clone());
                    scan_failure = Some(error);
                    BTreeMap::new()
                }
                Err(error) => {
                    observed.extend(error.observed_children.clone());
                    fatal_failure = Some((error.phase, error.reason.clone()));
                    scan_failure = Some(error);
                    BTreeMap::new()
                }
            };
        observed.extend(children);

        let mut still_present = BTreeSet::new();
        let mut no_longer_present = Vec::new();
        let mut identity_failure: Option<(libc::pid_t, String)> = None;
        for (pid, identity) in &observed {
            match observe_verification_process(*pid) {
                Ok(Some(current))
                    if current.start_time_ticks == identity.start_time_ticks
                        && current.parent_process_id == leader as libc::pid_t =>
                {
                    still_present.insert(*pid);
                    let killed = unsafe { libc::kill(*pid, libc::SIGKILL) };
                    if killed != 0 {
                        let error = std::io::Error::last_os_error();
                        if error.raw_os_error() != Some(libc::ESRCH)
                            && error.raw_os_error() != Some(libc::EINTR)
                        {
                            fatal_failure = Some((
                                "signal_child",
                                format!("terminate owned verification descendant {pid}: {error}"),
                            ));
                        }
                    }
                }
                Ok(Some(current)) if current.start_time_ticks == identity.start_time_ticks => {
                    identity_failure = Some((
                        *pid,
                        format!(
                            "owned verification child changed parent from {leader} to {}",
                            current.parent_process_id
                        ),
                    ));
                }
                Ok(_) => {
                    no_longer_present.push(*pid);
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    no_longer_present.push(*pid);
                }
                Err(error) => {
                    identity_failure = Some((*pid, error.to_string()));
                }
            }
        }
        for pid in no_longer_present {
            observed.remove(&pid);
        }
        if let Some((pid, reason)) = identity_failure {
            fatal_failure = Some((
                "verify_child_identity",
                format!("verify owned verification descendant {pid}: {reason}"),
            ));
            scan_failure = Some(VerificationChildScanError {
                phase: "verify_child_identity",
                reason: format!("verify owned verification descendant {pid}: {reason}"),
                retryable: false,
                observed_children: observed.clone(),
            });
        }

        if let Some((phase, reason)) = fatal_failure {
            return Err(cleanup_uncertainty(
                phase,
                &reason,
                &observed.keys().copied().collect(),
            ));
        }

        let remaining: BTreeSet<_> = observed.keys().copied().collect();
        if no_waitable_children && still_present.is_empty() && remaining.is_empty() {
            if let Some(error) = scan_failure.as_ref() {
                if error.retryable && Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(10));
                    continue;
                }
                return Err(cleanup_uncertainty(error.phase, &error.reason, &remaining));
            }
            return Ok(());
        }
        if Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

#[cfg(target_os = "linux")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct VerificationProcessIdentity {
    parent_process_id: libc::pid_t,
    start_time_ticks: u64,
}

#[cfg(target_os = "linux")]
#[derive(Debug)]
struct VerificationChildScanError {
    phase: &'static str,
    reason: String,
    retryable: bool,
    observed_children: BTreeMap<libc::pid_t, VerificationProcessIdentity>,
}

#[cfg(target_os = "linux")]
const MAX_VERIFICATION_SUPERVISOR_DESCENDANTS: usize = 4096;
#[cfg(target_os = "linux")]
const MAX_VERIFICATION_PROC_ENTRIES: usize = 65_536;
#[cfg(target_os = "linux")]
const MAX_VERIFICATION_PROC_STAT_BYTES: usize = 16 * 1024;
#[cfg(target_os = "linux")]
const MAX_VERIFICATION_PROC_SCAN_BYTES: usize = 16 * 1024 * 1024;
#[cfg(target_os = "linux")]
const MAX_VERIFICATION_PROC_CLEANUP_ENTRIES: usize = 1_048_576;
#[cfg(target_os = "linux")]
const MAX_VERIFICATION_PROC_CLEANUP_BYTES: usize = 128 * 1024 * 1024;

#[cfg(target_os = "linux")]
#[derive(Default)]
struct VerificationProcScanBudget {
    entries_scanned: usize,
    stat_bytes_read: usize,
}

#[cfg(target_os = "linux")]
struct VerificationDirectChildSnapshot {
    children: BTreeMap<libc::pid_t, VerificationProcessIdentity>,
}

#[cfg(target_os = "linux")]
fn observe_verification_supervisor_children(
    leader: u32,
    deadline: Instant,
    budget: &mut VerificationProcScanBudget,
) -> Result<VerificationDirectChildSnapshot, VerificationChildScanError> {
    let leader = leader as libc::pid_t;
    let mut children = BTreeMap::new();
    let mut process_entries_scanned = 0_usize;
    let mut stat_bytes_read = 0_usize;
    let mut disappearing_process = None;
    let entries = std::fs::read_dir("/proc").map_err(|error| VerificationChildScanError {
        phase: "enumerate_proc",
        reason: format!("enumerate /proc for verification children: {error}"),
        retryable: is_recoverable_cleanup_io(&error),
        observed_children: children.clone(),
    })?;

    for entry in entries {
        if Instant::now() >= deadline {
            return Err(VerificationChildScanError {
                phase: "scan_proc",
                reason: "verification /proc scan exceeded cleanup deadline".into(),
                retryable: true,
                observed_children: children,
            });
        }
        process_entries_scanned = process_entries_scanned.saturating_add(1);
        budget.entries_scanned = budget.entries_scanned.saturating_add(1);
        if process_entries_scanned > MAX_VERIFICATION_PROC_ENTRIES {
            return Err(VerificationChildScanError {
                phase: "scan_proc",
                reason: "verification /proc entry count exceeds its bound".into(),
                retryable: false,
                observed_children: children,
            });
        }
        if budget.entries_scanned > MAX_VERIFICATION_PROC_CLEANUP_ENTRIES {
            return Err(VerificationChildScanError {
                phase: "scan_proc",
                reason: "verification cleanup /proc entry budget exceeded".into(),
                retryable: false,
                observed_children: children,
            });
        }
        let entry = entry.map_err(|error| VerificationChildScanError {
            phase: "read_proc_entry",
            reason: format!("read /proc entry: {error}"),
            retryable: is_recoverable_cleanup_io(&error),
            observed_children: children.clone(),
        })?;
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        let Ok(pid) = name.parse::<libc::pid_t>() else {
            continue;
        };
        if pid <= 1 || pid == leader {
            continue;
        }
        match read_verification_process_identity(pid, ProcStatObservation::Scan) {
            Ok(Some((identity, bytes_read))) => {
                stat_bytes_read = stat_bytes_read.saturating_add(bytes_read);
                budget.stat_bytes_read = budget.stat_bytes_read.saturating_add(bytes_read);
                if stat_bytes_read > MAX_VERIFICATION_PROC_SCAN_BYTES {
                    return Err(VerificationChildScanError {
                        phase: "scan_proc",
                        reason: "verification /proc stat bytes exceed their bound".into(),
                        retryable: false,
                        observed_children: children,
                    });
                }
                if budget.stat_bytes_read > MAX_VERIFICATION_PROC_CLEANUP_BYTES {
                    return Err(VerificationChildScanError {
                        phase: "scan_proc",
                        reason: "verification cleanup /proc byte budget exceeded".into(),
                        retryable: false,
                        observed_children: children,
                    });
                }
                if identity.parent_process_id == leader {
                    children.insert(pid, identity);
                    if children.len() > MAX_VERIFICATION_SUPERVISOR_DESCENDANTS {
                        return Err(VerificationChildScanError {
                            phase: "scan_proc",
                            reason: "verification direct child count exceeds its bound".into(),
                            retryable: false,
                            observed_children: children,
                        });
                    }
                }
            }
            Ok(None) => {
                disappearing_process.get_or_insert(pid);
            }
            Err(error) if is_recoverable_cleanup_io(&error) => {
                return Err(VerificationChildScanError {
                    phase: "read_proc_stat",
                    reason: format!("read /proc/{pid}/stat: {error}"),
                    retryable: true,
                    observed_children: children,
                });
            }
            Err(error) => {
                return Err(VerificationChildScanError {
                    phase: "read_proc_stat",
                    reason: format!("read /proc/{pid}/stat: {error}"),
                    retryable: false,
                    observed_children: children,
                });
            }
        };
    }
    if let Some(pid) = disappearing_process {
        return Err(VerificationChildScanError {
            phase: "proc_entry_race",
            reason: format!("/proc/{pid}/stat disappeared during bounded scan"),
            retryable: true,
            observed_children: children,
        });
    }
    Ok(VerificationDirectChildSnapshot { children })
}

#[cfg(target_os = "linux")]
fn observe_verification_process(
    pid: libc::pid_t,
) -> std::io::Result<Option<VerificationProcessIdentity>> {
    read_verification_process_identity(pid, ProcStatObservation::ConfirmIdentity)
        .map(|identity| identity.map(|(identity, _)| identity))
}

#[cfg(target_os = "linux")]
enum ProcStatObservation {
    Scan,
    ConfirmIdentity,
}

#[cfg(target_os = "linux")]
impl ProcStatObservation {
    fn read(self, file: impl Read) -> std::io::Result<Option<Vec<u8>>> {
        let mut bytes = Vec::with_capacity(512);
        match file
            .take(MAX_VERIFICATION_PROC_STAT_BYTES as u64 + 1)
            .read_to_end(&mut bytes)
        {
            Ok(_) => Ok(Some(bytes)),
            Err(error)
                if matches!(self, Self::Scan) && error.raw_os_error() == Some(libc::ESRCH) =>
            {
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }
}

#[cfg(target_os = "linux")]
fn read_verification_process_identity(
    pid: libc::pid_t,
    observation: ProcStatObservation,
) -> std::io::Result<Option<(VerificationProcessIdentity, usize)>> {
    let file = match std::fs::File::open(format!("/proc/{pid}/stat")) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let Some(bytes) = observation.read(file)? else {
        return Ok(None);
    };
    if bytes.len() > MAX_VERIFICATION_PROC_STAT_BYTES {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("Linux process stat exceeds {MAX_VERIFICATION_PROC_STAT_BYTES} bytes"),
        ));
    }
    let Some(end_comm) = bytes.iter().rposition(|byte| *byte == b')') else {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "malformed Linux process stat record",
        ));
    };
    let stat_pid_end = bytes.iter().position(|byte| *byte == b' ').ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "Linux process stat record has no pid delimiter",
        )
    })?;
    let stat_pid = std::str::from_utf8(&bytes[..stat_pid_end])
        .map_err(|_| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "Linux process stat pid is not ASCII",
            )
        })?
        .parse::<libc::pid_t>()
        .map_err(|_| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "Linux process stat pid is invalid",
            )
        })?;
    if stat_pid != pid {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "Linux process stat pid does not match requested pid",
        ));
    }
    let fields = std::str::from_utf8(&bytes[end_comm + 1..])
        .map_err(|_| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "Linux process stat fields are not ASCII",
            )
        })?
        .split_whitespace()
        .collect::<Vec<_>>();
    let parent_process_id = fields
        .get(1)
        .ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "Linux process stat record is missing parent pid",
            )
        })?
        .parse::<libc::pid_t>()
        .map_err(|_| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "Linux process stat parent pid is invalid",
            )
        })?;
    let start_time_ticks = fields
        .get(19)
        .ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "Linux process stat record is missing start time",
            )
        })?
        .parse::<u64>()
        .map_err(|_| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "Linux process stat start time is invalid",
            )
        })?;
    Ok(Some((
        VerificationProcessIdentity {
            parent_process_id,
            start_time_ticks,
        },
        bytes.len(),
    )))
}

#[cfg(target_os = "linux")]
fn is_recoverable_cleanup_io(error: &std::io::Error) -> bool {
    matches!(
        error.kind(),
        std::io::ErrorKind::Interrupted | std::io::ErrorKind::WouldBlock
    )
}

#[cfg(target_os = "linux")]
fn cleanup_uncertainty(
    phase: &str,
    reason: &str,
    remaining_pids: &BTreeSet<libc::pid_t>,
) -> CleanupUncertainty {
    let mut pids = Vec::with_capacity(remaining_pids.len().min(MAX_CLEANUP_REMAINING_PIDS));
    let mut truncated = false;
    for pid in remaining_pids {
        if pids.len() == MAX_CLEANUP_REMAINING_PIDS {
            truncated = true;
            break;
        }
        if let Ok(pid) = u32::try_from(*pid) {
            pids.push(pid);
        }
    }
    CleanupUncertainty {
        phase: phase.to_owned(),
        reason: truncate_diagnostic(reason, MAX_CLEANUP_DIAGNOSTIC_BYTES / 2),
        remaining_pids: pids,
        remaining_pids_truncated: truncated,
    }
}

fn truncate_diagnostic(value: &str, max_bytes: usize) -> String {
    if value.len() <= max_bytes {
        return value.to_owned();
    }
    let mut end = max_bytes;
    while !value.is_char_boundary(end) {
        end -= 1;
    }
    value[..end].to_owned()
}

fn apply_cleanup_uncertainty(outcome: &mut ExecutionOutcome, uncertainty: CleanupUncertainty) {
    outcome.passed = false;
    outcome.cleanup_uncertain = Some(uncertainty.clone());
    let marker = b"\ncleanup_uncertain: ";
    let diagnostic = serde_json::to_vec(&uncertainty)
        .unwrap_or_else(|_| b"{\"phase\":\"serialize\",\"reason\":\"encoding failure\"}".to_vec());
    let diagnostic = &diagnostic[..diagnostic.len().min(MAX_CLEANUP_DIAGNOSTIC_BYTES)];
    let reserved = marker.len().saturating_add(diagnostic.len());
    let keep = MAX_CAPTURE_BYTES_PER_STREAM.saturating_sub(reserved);
    if outcome.stderr.len() > keep {
        outcome.stderr.truncate(keep);
        outcome.stderr_truncated = true;
    }
    outcome.stderr.extend_from_slice(marker);
    outcome.stderr.extend_from_slice(diagnostic);
    outcome.output_truncated = outcome.stdout_truncated || outcome.stderr_truncated;
    outcome.output_digest = execution_outcome_digest(outcome);
}

fn merge_cleanup_uncertainty(outcome: &mut ExecutionOutcome, additional: CleanupUncertainty) {
    let Some(mut combined) = outcome.cleanup_uncertain.take() else {
        apply_cleanup_uncertainty(outcome, additional);
        return;
    };
    let marker = b"\ncleanup_uncertain: ";
    if let Some(position) = outcome
        .stderr
        .windows(marker.len())
        .rposition(|window| window == marker)
    {
        outcome.stderr.truncate(position);
    }
    if combined.phase != additional.phase {
        combined.phase =
            truncate_diagnostic(&format!("{};{}", combined.phase, additional.phase), 256);
    }
    if combined.reason != additional.reason {
        combined.reason = truncate_diagnostic(
            &format!("{};{}", combined.reason, additional.reason),
            MAX_CLEANUP_DIAGNOSTIC_BYTES / 2,
        );
    }
    combined.remaining_pids.extend(additional.remaining_pids);
    combined.remaining_pids.sort_unstable();
    combined.remaining_pids.dedup();
    if combined.remaining_pids.len() > MAX_CLEANUP_REMAINING_PIDS {
        combined.remaining_pids.truncate(MAX_CLEANUP_REMAINING_PIDS);
        combined.remaining_pids_truncated = true;
    }
    combined.remaining_pids_truncated |= additional.remaining_pids_truncated;
    apply_cleanup_uncertainty(outcome, combined);
}

#[cfg(not(target_os = "linux"))]
fn execution_outcome_digest(outcome: &ExecutionOutcome) -> Option<String> {
    let identity = OutputIdentity {
        success: outcome.passed,
        exit_code: outcome.exit_code,
        termination_signal: outcome.termination_signal,
        stdout: &outcome.stdout,
        stderr: &outcome.stderr,
        stdout_truncated: outcome.stdout_truncated,
        stderr_truncated: outcome.stderr_truncated,
        timed_out: outcome.timed_out,
        task_output_capture: outcome.task_output_capture.as_ref(),
    };
    serde_json::to_vec(&identity)
        .ok()
        .map(|bytes| Digest::sha256_bytes(&bytes).to_string())
}

#[cfg(target_os = "linux")]
fn execution_outcome_digest(outcome: &ExecutionOutcome) -> Option<String> {
    let identity = OutputIdentity {
        success: outcome.passed,
        exit_code: outcome.exit_code,
        termination_signal: outcome.termination_signal,
        stdout: &outcome.stdout,
        stderr: &outcome.stderr,
        stdout_truncated: outcome.stdout_truncated,
        stderr_truncated: outcome.stderr_truncated,
        timed_out: outcome.timed_out,
        task_output_capture: outcome.task_output_capture.as_ref(),
    };
    serde_json::to_vec(&identity)
        .ok()
        .map(|bytes| Digest::sha256_bytes(&bytes).to_string())
}

fn execute_captured_with_supervisor(
    command: &VerificationCommand,
    observer: Option<&ProcessObserver>,
    process_start_gate: Option<&ProcessStartGate>,
    supervisor: Option<&VerificationSupervisorLaunch>,
) -> ExecutionOutcome {
    let Some(supervisor) = supervisor else {
        return execute_captured(command, observer, process_start_gate);
    };
    execute_supervised_captured(command, observer, process_start_gate, supervisor)
}

fn execute_supervised_captured(
    command: &VerificationCommand,
    observer: Option<&ProcessObserver>,
    process_start_gate: Option<&ProcessStartGate>,
    supervisor: &VerificationSupervisorLaunch,
) -> ExecutionOutcome {
    let started = Instant::now();
    let timeout_seconds = command.timeout_seconds;
    let timeout = command.timeout();
    let deadline_ms = unix_epoch_millis().saturating_add(timeout.as_nanos().div_ceil(1_000_000));
    let mut target_process_id = None;
    let mut startup_reader = None;
    let mut message_receiver = None;
    let mut initial_message = None;
    #[cfg(windows)]
    let mut windows_tree = None;
    let mut spawn = || {
        #[cfg(windows)]
        {
            spawn_verification_supervisor(
                command,
                supervisor,
                &mut target_process_id,
                &mut startup_reader,
                &mut message_receiver,
                &mut initial_message,
                &mut windows_tree,
            )
        }
        #[cfg(not(windows))]
        {
            spawn_verification_supervisor(
                command,
                supervisor,
                &mut target_process_id,
                &mut startup_reader,
                &mut message_receiver,
                &mut initial_message,
            )
        }
    };
    let worker = match process_start_gate {
        Some(gate) => gate(&command.id, &mut spawn),
        None => spawn(),
    };
    let mut worker = match worker {
        Ok(worker) => worker,
        Err(error) => {
            return failed_execution_outcome(started, timeout_seconds, deadline_ms, error);
        }
    };
    let worker_id = worker.id();
    let mut parent_group_signal_diagnostic = None;
    let Some(target_id) = target_process_id else {
        if let Some(VerificationSupervisorMessage::Outcome { outcome: wire }) =
            initial_message.take()
        {
            close_supervisor_input(&mut worker);
            let mut forced = false;
            let status = wait_supervisor_cleanup_recording(
                &mut worker,
                worker_id,
                SUPERVISOR_PARENT_CLEANUP_GRACE,
                &mut forced,
                message_receiver.as_ref(),
                &mut parent_group_signal_diagnostic,
            );
            join_startup_reader(&mut startup_reader);
            let mut outcome = match ExecutionOutcome::try_from(*wire) {
                Ok(outcome) => outcome,
                Err(error) => {
                    return failed_cleanup_uncertain_outcome(
                        started,
                        timeout_seconds,
                        deadline_ms,
                        "decode_initial_outcome",
                        &error,
                        &[worker_id],
                    );
                }
            };
            if forced || status.is_none() {
                merge_cleanup_uncertainty(
                    &mut outcome,
                    parent_cleanup_uncertainty(
                        "parent_forced_supervisor_termination",
                        "supervisor did not finish after its initial outcome",
                        &[worker_id],
                    ),
                );
            }
            if let Some(diagnostic) = parent_group_signal_diagnostic.as_deref() {
                merge_cleanup_uncertainty(
                    &mut outcome,
                    parent_cleanup_uncertainty(
                        "mac_original_group_signal",
                        diagnostic,
                        &[worker_id],
                    ),
                );
            }
            if status.is_some_and(|status| !status.success()) {
                outcome.passed = false;
            }
            outcome.deadline_ms = deadline_ms;
            outcome.elapsed_ms = started.elapsed().as_millis();
            outcome.output_digest = execution_outcome_digest(&outcome);
            return outcome;
        }
        let forced = terminate_supervisor_worker(
            &mut worker,
            worker_id,
            SUPERVISOR_PARENT_CLEANUP_GRACE,
            message_receiver.as_ref(),
        );
        join_startup_reader(&mut startup_reader);
        return if forced {
            failed_cleanup_uncertain_outcome(
                started,
                timeout_seconds,
                deadline_ms,
                "parent_forced_supervisor_termination",
                "supervisor did not stop after the bounded parent-close grace",
                &[worker_id],
            )
        } else {
            failed_execution_outcome(
                started,
                timeout_seconds,
                deadline_ms,
                "verification supervisor omitted the command process identity".into(),
            )
        };
    };

    if let Some(observer) = observer
        && let Err(error) = observer(&command.id, target_id, true)
    {
        close_supervisor_input(&mut worker);
        let forced = terminate_supervisor_worker(
            &mut worker,
            worker_id,
            SUPERVISOR_PARENT_CLEANUP_GRACE,
            message_receiver.as_ref(),
        );
        join_startup_reader(&mut startup_reader);
        let _ = observer(&command.id, target_id, false);
        #[cfg(windows)]
        drop(windows_tree);
        return if forced {
            failed_cleanup_uncertain_outcome(
                started,
                timeout_seconds,
                deadline_ms,
                "observer_failure_cleanup",
                &error,
                &[worker_id, target_id],
            )
        } else {
            observer_failed_outcome(started, timeout_seconds, deadline_ms, error)
        };
    }

    let command_deadline = Instant::now() + timeout;
    let mut parent_timed_out = false;
    let mut cleanup_forced_termination = false;
    #[cfg(unix)]
    let mut retained_owner = false;
    #[cfg(not(unix))]
    let retained_owner = false;
    #[cfg(unix)]
    let mut protocol_error: Option<String> = None;
    #[cfg(not(unix))]
    let protocol_error: Option<String> = None;
    #[cfg(unix)]
    let mut terminal_close_deadline = None;
    let worker_status = loop {
        #[cfg(unix)]
        if let Some(messages) = message_receiver.as_ref() {
            if let Err(error) = messages.pump() {
                protocol_error = Some(error);
                close_supervisor_input(&mut worker);
                cleanup_forced_termination = true;
                break wait_supervisor_cleanup_recording(
                    &mut worker,
                    worker_id,
                    SUPERVISOR_PROTOCOL_CLOSE_GRACE,
                    &mut cleanup_forced_termination,
                    message_receiver.as_ref(),
                    &mut parent_group_signal_diagnostic,
                );
            }
            if messages.owner_retained() {
                retained_owner = true;
                break None;
            }
            if messages.terminal_seen() {
                close_supervisor_input(&mut worker);
                terminal_close_deadline
                    .get_or_insert(Instant::now() + SUPERVISOR_PROTOCOL_CLOSE_GRACE);
            }
        }
        #[cfg(unix)]
        let worker_poll = match observe_owned_supervisor_exit(&mut worker) {
            Ok(true)
                if message_receiver
                    .as_ref()
                    .is_some_and(VerificationSupervisorMessages::completed_naturally) =>
            {
                worker.try_wait()
            }
            Ok(true) => {
                terminal_close_deadline
                    .get_or_insert(Instant::now() + SUPERVISOR_PROTOCOL_CLOSE_GRACE);
                Ok(None)
            }
            Ok(false) => Ok(None),
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => Ok(None),
            Err(error) => Err(error),
        };
        #[cfg(not(unix))]
        let worker_poll = worker.try_wait();
        #[cfg(unix)]
        if terminal_close_deadline.is_some_and(|deadline| Instant::now() >= deadline)
            && matches!(worker_poll, Ok(None))
        {
            protocol_error = Some("verification supervisor did not reach natural control EOF and exit within its close deadline".into());
            close_supervisor_input(&mut worker);
            cleanup_forced_termination = true;
            break wait_supervisor_cleanup_recording(
                &mut worker,
                worker_id,
                SUPERVISOR_PROTOCOL_CLOSE_GRACE,
                &mut cleanup_forced_termination,
                message_receiver.as_ref(),
                &mut parent_group_signal_diagnostic,
            );
        }
        match worker_poll {
            Ok(Some(status)) => break Some(status),
            Ok(None) if composition::owner_interruption_signal().is_some() => {
                close_supervisor_input(&mut worker);
                break wait_supervisor_cleanup_recording(
                    &mut worker,
                    worker_id,
                    SUPERVISOR_PARENT_CLEANUP_GRACE,
                    &mut cleanup_forced_termination,
                    message_receiver.as_ref(),
                    &mut parent_group_signal_diagnostic,
                );
            }
            Ok(None) if Instant::now() < command_deadline + SUPERVISOR_CLEANUP_GRACE => {
                std::thread::sleep(Duration::from_millis(10));
            }
            Ok(None) if !parent_timed_out => {
                parent_timed_out = true;
                close_supervisor_input(&mut worker);
                match wait_supervisor_cleanup_recording(
                    &mut worker,
                    worker_id,
                    SUPERVISOR_PARENT_CLEANUP_GRACE,
                    &mut cleanup_forced_termination,
                    message_receiver.as_ref(),
                    &mut parent_group_signal_diagnostic,
                ) {
                    Some(status) => break Some(status),
                    None => break None,
                }
            }
            Ok(None) => break None,
            Err(error) => {
                close_supervisor_input(&mut worker);
                let _ = terminate_supervisor_worker(
                    &mut worker,
                    worker_id,
                    SUPERVISOR_PARENT_CLEANUP_GRACE,
                    message_receiver.as_ref(),
                );
                join_startup_reader(&mut startup_reader);
                #[cfg(windows)]
                drop(windows_tree);
                return failed_cleanup_uncertain_outcome(
                    started,
                    timeout_seconds,
                    deadline_ms,
                    "parent_wait_error",
                    &format!("wait for verification supervisor: {error}"),
                    &[worker_id, target_id],
                );
            }
        }
    };
    close_supervisor_input(&mut worker);
    #[cfg(windows)]
    drop(windows_tree);
    #[cfg(unix)]
    let response_timeout = SUPERVISOR_PROTOCOL_CLOSE_GRACE;
    #[cfg(not(unix))]
    let response_timeout = SUPERVISOR_STARTUP_DEADLINE;
    let response = if let Some(error) = protocol_error {
        Err(error)
    } else if worker_status.is_some() || retained_owner {
        match message_receiver.as_ref() {
            Some(receiver) => receiver
                .recv_timeout(response_timeout)
                .map_err(|error| format!("read verification supervisor outcome: {error}"))
                .and_then(|message| message),
            None => Err("verification supervisor message channel is unavailable".into()),
        }
    } else {
        Err("verification supervisor did not exit within its cleanup deadline".into())
    };
    join_startup_reader(&mut startup_reader);
    let observer_error =
        observer.and_then(|observer| observer(&command.id, target_id, false).err());
    let mut outcome = match response {
        Ok(VerificationSupervisorMessage::Outcome { outcome }) => {
            match ExecutionOutcome::try_from(*outcome) {
                Ok(outcome) => outcome,
                Err(error) => {
                    return failed_cleanup_uncertain_outcome(
                        started,
                        timeout_seconds,
                        deadline_ms,
                        "decode_outcome",
                        &format!("decode verification supervisor outcome: {error}"),
                        &[target_id],
                    );
                }
            }
        }
        Ok(VerificationSupervisorMessage::Error { message }) => {
            return failed_cleanup_uncertain_outcome(
                started,
                timeout_seconds,
                deadline_ms,
                "supervisor_error_message",
                &format!("verification supervisor failed: {message}"),
                &[target_id],
            );
        }
        Ok(_) => {
            return failed_cleanup_uncertain_outcome(
                started,
                timeout_seconds,
                deadline_ms,
                "unexpected_supervisor_message",
                "verification supervisor returned an unexpected message",
                &[target_id],
            );
        }
        Err(error) => {
            return failed_cleanup_uncertain_outcome(
                started,
                timeout_seconds,
                deadline_ms,
                "supervisor_outcome_channel",
                &error,
                &[target_id],
            );
        }
    };
    if worker_status.is_none() && !retained_owner {
        outcome.passed = false;
        outcome.timed_out |= parent_timed_out;
        outcome.exit_code = None;
        append_observer_error(
            &mut outcome.stderr,
            Some("verification supervisor did not exit within its cleanup deadline"),
        );
        outcome.output_truncated = outcome.stdout_truncated || outcome.stderr_truncated;
    } else if worker_status.is_some_and(|status| !status.success()) {
        outcome.passed = false;
        outcome.exit_code = None;
        append_observer_error(
            &mut outcome.stderr,
            Some("verification supervisor exited unsuccessfully"),
        );
        outcome.output_truncated = outcome.stdout_truncated || outcome.stderr_truncated;
    }
    if parent_timed_out {
        outcome.passed = false;
        outcome.timed_out = true;
        outcome.exit_code = None;
    }
    if let Some(error) = observer_error {
        outcome.passed = false;
        append_observer_error(&mut outcome.stderr, Some(&error));
        outcome.output_truncated = outcome.stdout_truncated || outcome.stderr_truncated;
    }
    if cleanup_forced_termination {
        let uncertainty = parent_cleanup_uncertainty(
            "parent_forced_supervisor_termination",
            "supervisor did not stop within the bounded parent-close grace",
            &[worker_id, target_id],
        );
        merge_cleanup_uncertainty(&mut outcome, uncertainty);
    }
    if let Some(diagnostic) = parent_group_signal_diagnostic.as_deref() {
        merge_cleanup_uncertainty(
            &mut outcome,
            parent_cleanup_uncertainty(
                "mac_original_group_signal",
                diagnostic,
                &[worker_id, target_id],
            ),
        );
    }
    outcome.deadline_ms = deadline_ms;
    outcome.elapsed_ms = started.elapsed().as_millis();
    outcome.output_digest = execution_outcome_digest(&outcome);
    outcome
}

fn spawn_verification_supervisor(
    command: &VerificationCommand,
    supervisor: &VerificationSupervisorLaunch,
    target_process_id: &mut Option<u32>,
    startup_reader: &mut Option<VerificationSupervisorReader>,
    message_receiver: &mut Option<VerificationSupervisorMessages>,
    initial_message: &mut Option<VerificationSupervisorMessage>,
    #[cfg(windows)] windows_tree: &mut Option<WindowsProcessTree>,
) -> Result<Child, String> {
    let task_output_capture = supervisor.task_output_capture.as_ref().and_then(|capture| {
        capture
            .max_bytes_per_command
            .map(|max_bytes| SupervisorTaskOutputCapture {
                directory: capture.directory.clone(),
                max_bytes,
            })
    });
    let request = VerificationSupervisorRequest::from_command(
        command,
        supervisor.cleanup_context.clone(),
        task_output_capture,
    );
    let mut request_bytes = serde_json::to_vec(&request)
        .map_err(|error| format!("encode verification supervisor request: {error}"))?;
    if request_bytes.len() + 1 > MAX_SUPERVISOR_REQUEST_BYTES {
        return Err("verification supervisor request exceeds its byte limit".into());
    }
    request_bytes.push(b'\n');
    let mut process = Command::new(&supervisor.executable);
    process
        .args(&supervisor.arguments)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    #[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
    process.envs(supervisor.extra_environment.iter().cloned());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        process.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        process.creation_flags(windows_sys::Win32::System::Threading::CREATE_SUSPENDED);
    }
    let mut child = process
        .spawn()
        .map_err(|error| format!("spawn verification supervisor: {error}"))?;
    #[cfg(target_os = "macos")]
    mac_register_spawned_child(&child);
    let worker_id = child.id();
    #[cfg(windows)]
    {
        let Some(tree) = WindowsProcessTree::attach(&child) else {
            terminate_supervisor_worker(&mut child, worker_id, SUPERVISOR_CLEANUP_GRACE, None);
            return Err("attach verification supervisor to its process job".into());
        };
        if !resume_suspended_process(&child) {
            drop(tree);
            terminate_supervisor_worker(&mut child, worker_id, SUPERVISOR_CLEANUP_GRACE, None);
            return Err("resume verification supervisor process".into());
        }
        *windows_tree = Some(tree);
    }
    let Some(stderr) = child.stderr.take() else {
        let error = "verification supervisor stderr pipe is unavailable";
        let forced =
            terminate_supervisor_worker(&mut child, worker_id, SUPERVISOR_CLEANUP_GRACE, None);
        return Err(if forced {
            uncertain_launch_error(
                error,
                &parent_cleanup_uncertainty("message_transport_setup", error, &[worker_id]),
            )
        } else {
            error.into()
        });
    };
    let (receiver, reader) = match supervisor_message_transport(stderr) {
        Ok(transport) => transport,
        Err(error) => {
            let forced =
                terminate_supervisor_worker(&mut child, worker_id, SUPERVISOR_CLEANUP_GRACE, None);
            return Err(if forced {
                uncertain_launch_error(
                    &error,
                    &parent_cleanup_uncertainty("message_transport_setup", &error, &[worker_id]),
                )
            } else {
                error
            });
        }
    };
    *startup_reader = reader;
    let start_message = match exchange_verification_supervisor_startup(
        child.stdin.as_mut(),
        &request_bytes,
        &receiver,
        SUPERVISOR_STARTUP_DEADLINE,
    ) {
        Ok(message) => message,
        Err(VerificationSupervisorStartupError::Request(error)) => {
            close_supervisor_input(&mut child);
            let _ = terminate_supervisor_worker(
                &mut child,
                worker_id,
                SUPERVISOR_PARENT_CLEANUP_GRACE,
                Some(&receiver),
            );
            join_startup_reader(startup_reader);
            let message = format!("write verification supervisor request: {error}");
            return Err(uncertain_launch_error(
                &message,
                &parent_cleanup_uncertainty("request_channel", &message, &[worker_id]),
            ));
        }
        Err(VerificationSupervisorStartupError::Message(error)) => {
            close_supervisor_input(&mut child);
            let _ = terminate_supervisor_worker(
                &mut child,
                worker_id,
                SUPERVISOR_PARENT_CLEANUP_GRACE,
                Some(&receiver),
            );
            join_startup_reader(startup_reader);
            return Err(uncertain_launch_error(
                &error,
                &parent_cleanup_uncertainty("startup_message_channel", &error, &[worker_id]),
            ));
        }
        Err(VerificationSupervisorStartupError::Receive(error)) => {
            close_supervisor_input(&mut child);
            let _ = terminate_supervisor_worker(
                &mut child,
                worker_id,
                SUPERVISOR_PARENT_CLEANUP_GRACE,
                Some(&receiver),
            );
            join_startup_reader(startup_reader);
            let message = format!("verification supervisor start handshake failed: {error}");
            return Err(uncertain_launch_error(
                &message,
                &parent_cleanup_uncertainty("startup_handshake", &message, &[worker_id]),
            ));
        }
    };
    match start_message {
        VerificationSupervisorMessage::Started {
            process_id: Some(process_id),
            error: None,
        } if process_id != 0 => *target_process_id = Some(process_id),
        message @ VerificationSupervisorMessage::Outcome { .. } => {
            *initial_message = Some(message);
            *message_receiver = Some(receiver);
            return Ok(child);
        }
        VerificationSupervisorMessage::Started {
            error: Some(error), ..
        } => {
            close_supervisor_input(&mut child);
            let forced = terminate_supervisor_worker(
                &mut child,
                worker_id,
                SUPERVISOR_PARENT_CLEANUP_GRACE,
                Some(&receiver),
            );
            join_startup_reader(startup_reader);
            return Err(if forced {
                uncertain_launch_error(
                    &error,
                    &parent_cleanup_uncertainty("startup_error_cleanup", &error, &[worker_id]),
                )
            } else {
                error
            });
        }
        _ => {
            close_supervisor_input(&mut child);
            let _ = terminate_supervisor_worker(
                &mut child,
                worker_id,
                SUPERVISOR_PARENT_CLEANUP_GRACE,
                Some(&receiver),
            );
            join_startup_reader(startup_reader);
            let message = "verification supervisor returned an invalid start identity";
            return Err(uncertain_launch_error(
                message,
                &parent_cleanup_uncertainty(message, message, &[worker_id]),
            ));
        }
    }
    *message_receiver = Some(receiver);
    Ok(child)
}

#[derive(Debug)]
enum VerificationSupervisorStartupError {
    Request(std::io::Error),
    Message(String),
    Receive(mpsc::RecvTimeoutError),
}

fn exchange_verification_supervisor_startup(
    stdin: Option<&mut std::process::ChildStdin>,
    request_bytes: &[u8],
    receiver: &VerificationSupervisorMessages,
    startup_timeout: Duration,
) -> Result<VerificationSupervisorMessage, VerificationSupervisorStartupError> {
    exchange_verification_supervisor_startup_with_writer(
        |_deadline| match stdin {
            #[cfg(unix)]
            Some(stdin) => {
                write_verification_supervisor_request_until(stdin, request_bytes, _deadline)
            }
            #[cfg(not(unix))]
            Some(stdin) => stdin.write_all(request_bytes).and_then(|()| stdin.flush()),
            None => Err(std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                "verification supervisor stdin pipe is unavailable",
            )),
        },
        receiver,
        startup_timeout,
    )
}

fn exchange_verification_supervisor_startup_with_writer(
    write_request: impl FnOnce(Instant) -> std::io::Result<()>,
    receiver: &VerificationSupervisorMessages,
    startup_timeout: Duration,
) -> Result<VerificationSupervisorMessage, VerificationSupervisorStartupError> {
    let deadline = Instant::now() + startup_timeout;
    write_request(deadline).map_err(VerificationSupervisorStartupError::Request)?;
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return Err(VerificationSupervisorStartupError::Receive(
            mpsc::RecvTimeoutError::Timeout,
        ));
    }
    receiver
        .recv_timeout(remaining)
        .map_err(VerificationSupervisorStartupError::Receive)?
        .map_err(VerificationSupervisorStartupError::Message)
}

#[cfg(unix)]
fn write_verification_supervisor_request_until(
    stdin: &mut std::process::ChildStdin,
    request_bytes: &[u8],
    deadline: Instant,
) -> std::io::Result<()> {
    supervisor_pipe::write_until(stdin, request_bytes, deadline)
}

#[cfg(all(test, unix))]
mod supervisor_startup_channel_tests {
    use super::*;

    const FIXTURE_MODE: &str = "AI_COCKPIT_STARTUP_CHANNEL_FIXTURE";
    const REQUEST_SIZE: usize = 1024 * 1024;

    #[test]
    fn startup_channel_fixture() {
        let Some(mode) = std::env::var_os(FIXTURE_MODE) else {
            return;
        };
        std::thread::spawn(|| {
            std::thread::sleep(Duration::from_secs(2));
            unsafe { libc::_exit(97) };
        });
        if mode == "never-read" {
            std::thread::sleep(Duration::from_millis(700));
            std::process::exit(0);
        }
        let mut request = vec![0_u8; REQUEST_SIZE];
        std::io::stdin()
            .lock()
            .read_exact(&mut request)
            .expect("fixture reads the exact transport payload");
        assert!(request.iter().all(|byte| *byte == b'x'));
        write_supervisor_start_message(Some(std::process::id()), None)
            .expect("fixture sends a real Started frame");
        std::process::exit(0);
    }

    fn fixture(
        mode: &str,
    ) -> (
        Child,
        VerificationSupervisorMessages,
        std::thread::JoinHandle<()>,
    ) {
        let mut child = Command::new(std::env::current_exe().expect("test executable"))
            .args([
                "--exact",
                "supervisor_startup_channel_tests::startup_channel_fixture",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(FIXTURE_MODE, mode)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn finite test-owned startup fixture");
        #[cfg(target_os = "linux")]
        {
            use std::os::fd::AsRawFd;
            let descriptor = child.stdin.as_ref().expect("fixture stdin").as_raw_fd();
            let capacity = unsafe { libc::fcntl(descriptor, libc::F_SETPIPE_SZ, 4096) };
            assert!(capacity > 0 && capacity < REQUEST_SIZE as libc::c_int);
        }
        let stderr = child.stderr.take().expect("fixture stderr");
        let (sender, receiver) = mpsc::sync_channel(4);
        let reader = std::thread::spawn(move || read_supervisor_messages(stderr, sender));
        (
            child,
            VerificationSupervisorMessages::from_channel(receiver),
            reader,
        )
    }

    fn finish_fixture(mut child: Child, reader: std::thread::JoinHandle<()>) {
        drop(child.stdin.take());
        let _ = child.kill();
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            if child
                .try_wait()
                .expect("observe exact fixture child")
                .is_some()
            {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "fixture did not reap in teardown"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        while !reader.is_finished() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(
            reader.is_finished(),
            "fixture response reader did not finish"
        );
        reader.join().expect("fixture response reader");
    }

    #[test]
    fn unread_request_returns_request_timeout_before_fixture_ttl() {
        let (mut child, receiver, reader) = fixture("never-read");
        let request = vec![b'x'; REQUEST_SIZE];
        let started = Instant::now();
        let result = exchange_verification_supervisor_startup(
            child.stdin.as_mut(),
            &request,
            &receiver,
            Duration::from_millis(80),
        );
        let elapsed = started.elapsed();
        finish_fixture(child, reader);
        assert!(
            matches!(result, Err(VerificationSupervisorStartupError::Request(ref error))
                if error.kind() == std::io::ErrorKind::TimedOut),
            "unread request must expire as a request timeout: {result:?}",
        );
        assert!(
            elapsed < Duration::from_millis(400),
            "phase took {elapsed:?}"
        );
    }

    #[test]
    fn request_and_started_share_one_startup_deadline() {
        use std::os::unix::net::UnixStream;

        let (mut writer, mut reader) = UnixStream::pair().expect("owned startup socket pair");
        let (sender, receiver) = mpsc::sync_channel(1);
        let messages = VerificationSupervisorMessages::from_channel(receiver);
        let request = b"request\n";
        let started = Instant::now();
        let mut write_completed_at = None;
        let result = exchange_verification_supervisor_startup_with_writer(
            |deadline| {
                supervisor_pipe::write_until(&mut writer, request, deadline)?;
                let mut observed = [0_u8; 8];
                reader.read_exact(&mut observed)?;
                assert_eq!(&observed, request, "fixture read the complete request");
                write_completed_at = Some(started.elapsed());
                sender
                    .send(Ok(VerificationSupervisorMessage::Started {
                        process_id: Some(123),
                        error: None,
                    }))
                    .expect("queue a complete Started frame");
                while Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(1));
                }
                Ok(())
            },
            &messages,
            Duration::from_millis(250),
        );
        assert!(
            write_completed_at.is_some(),
            "request write must finish before testing receive: {result:?}"
        );
        assert!(
            matches!(
                result,
                Err(VerificationSupervisorStartupError::Receive(
                    mpsc::RecvTimeoutError::Timeout
                ))
            ),
            "queued Started must not get a fresh deadline after request write at {write_completed_at:?}: {result:?}",
        );
    }

    #[test]
    fn complete_request_and_timely_started_preserve_process_identity() {
        let (mut child, receiver, reader) = fixture("immediate-start");
        let child_id = child.id();
        let request = vec![b'x'; REQUEST_SIZE];
        let result = exchange_verification_supervisor_startup(
            child.stdin.as_mut(),
            &request,
            &receiver,
            Duration::from_secs(2),
        );
        finish_fixture(child, reader);
        assert!(
            matches!(result, Ok(VerificationSupervisorMessage::Started {
                process_id: Some(pid), error: None
            }) if pid == child_id),
            "timely Started retains the real child identity: {result:?}",
        );
    }

    #[test]
    fn unix_pipe_delivers_started_before_reporting_missing_outcome() {
        let mut child = Command::new(std::env::current_exe().expect("test executable"))
            .args([
                "--exact",
                "supervisor_startup_channel_tests::startup_channel_fixture",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(FIXTURE_MODE, "immediate-start")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn finite test-owned startup fixture");
        let child_pid = child.id();
        child
            .stdin
            .take()
            .expect("fixture stdin")
            .write_all(&vec![b'x'; REQUEST_SIZE])
            .expect("send fixture request");
        assert!(child.wait().expect("reap fixture").success());
        let (messages, mut reader) =
            supervisor_message_transport(child.stderr.take().expect("fixture stderr"))
                .expect("real Unix pipe transport");
        let started = messages.recv_timeout(Duration::from_secs(1));
        assert!(
            matches!(started, Ok(Ok(VerificationSupervisorMessage::Started {
                process_id: Some(pid), error: None
            })) if pid == child_pid),
            "complete Started frame must preserve the observed PID before EOF: {started:?}"
        );
        let missing = messages.recv_timeout(Duration::from_secs(1));
        assert!(
            matches!(missing, Ok(Err(ref reason)) if reason.contains("closed before a complete outcome")),
            "missing Outcome must remain a protocol failure: {missing:?}"
        );
        join_startup_reader(&mut reader);
    }

    #[test]
    fn missing_request_pipe_remains_a_request_error() {
        let (_sender, receiver) = mpsc::sync_channel(4);
        let receiver = VerificationSupervisorMessages::from_channel(receiver);
        let result = exchange_verification_supervisor_startup(
            None,
            b"request\n",
            &receiver,
            Duration::from_millis(80),
        );
        assert!(
            matches!(result, Err(VerificationSupervisorStartupError::Request(ref error))
                if error.kind() == std::io::ErrorKind::BrokenPipe),
            "missing stdin must not become a receive timeout: {result:?}",
        );
    }
}

#[cfg(any(test, not(unix)))]
fn read_supervisor_messages(
    stderr: impl Read,
    sender: mpsc::SyncSender<Result<VerificationSupervisorMessage, String>>,
) {
    let mut reader = BufReader::new(stderr).take((MAX_SUPERVISOR_RESPONSE_BYTES + 1) as u64);
    let mut total_bytes = 0_usize;
    loop {
        let mut line = Vec::new();
        let count = match reader.read_until(b'\n', &mut line) {
            Ok(count) => count,
            Err(error) => {
                let _ = sender.send(Err(format!(
                    "read verification supervisor message: {error}"
                )));
                return;
            }
        };
        if count == 0 {
            let _ = sender.send(Err(
                "verification supervisor closed before its outcome".into()
            ));
            return;
        }
        total_bytes = total_bytes.saturating_add(count);
        if total_bytes > MAX_SUPERVISOR_RESPONSE_BYTES || line.last() != Some(&b'\n') {
            let _ = sender.send(Err(
                "verification supervisor messages exceed the byte limit or are unterminated".into(),
            ));
            return;
        }
        line.pop();
        let message = match serde_json::from_slice::<VerificationSupervisorMessage>(&line) {
            Ok(message) => message,
            Err(error) => {
                let _ = sender.send(Err(format!(
                    "decode verification supervisor message: {error}"
                )));
                return;
            }
        };
        let finished = matches!(
            &message,
            VerificationSupervisorMessage::Outcome { .. }
                | VerificationSupervisorMessage::Error { .. }
        );
        if sender.send(Ok(message)).is_err() || finished {
            return;
        }
    }
}

fn join_startup_reader(reader: &mut Option<VerificationSupervisorReader>) {
    #[cfg(unix)]
    {
        let _ = reader.take();
    }
    #[cfg(not(unix))]
    if let Some(reader) = reader.take() {
        let _ = reader.join();
    }
}

fn close_supervisor_input(child: &mut Child) {
    drop(child.stdin.take());
}

#[cfg(unix)]
fn observe_owned_supervisor_exit(child: &mut Child) -> std::io::Result<bool> {
    let exited = supervisor_pipe::observe_owned_child_exit(child)?;
    #[cfg(target_os = "macos")]
    mac_reject_known_identity_change(child)?;
    Ok(exited)
}

#[cfg(unix)]
struct SupervisorCleanupOperations {
    observe: fn(&mut Child) -> std::io::Result<bool>,
    reap: fn(&mut Child) -> std::io::Result<Option<std::process::ExitStatus>>,
}

#[cfg(unix)]
#[cfg(test)]
fn wait_supervisor_cleanup_with_operations(
    child: &mut Child,
    child_id: u32,
    grace: Duration,
    forced_termination: &mut bool,
    messages: Option<&VerificationSupervisorMessages>,
    observe: fn(&mut Child) -> std::io::Result<bool>,
    reap: fn(&mut Child) -> std::io::Result<Option<std::process::ExitStatus>>,
) -> Option<std::process::ExitStatus> {
    wait_supervisor_cleanup_with_operations_recording(
        child,
        child_id,
        grace,
        forced_termination,
        messages,
        &mut None,
        SupervisorCleanupOperations { observe, reap },
    )
}

#[cfg(unix)]
fn wait_supervisor_cleanup_with_operations_recording(
    child: &mut Child,
    child_id: u32,
    grace: Duration,
    forced_termination: &mut bool,
    messages: Option<&VerificationSupervisorMessages>,
    group_signal_diagnostic: &mut Option<String>,
    operations: SupervisorCleanupOperations,
) -> Option<std::process::ExitStatus> {
    let SupervisorCleanupOperations { observe, reap } = operations;
    if child.id() != child_id || !(2..=i32::MAX as u32).contains(&child_id) {
        *forced_termination = true;
        return None;
    }
    let deadline = Instant::now() + grace;
    let signal_at = deadline - grace.min(SUPERVISOR_PROTOCOL_CLOSE_GRACE);
    let mut signalled = false;
    loop {
        if Instant::now() >= deadline {
            *forced_termination = true;
            return None;
        }
        if let Some(messages) = messages
            && messages.pump().is_err()
        {
            *forced_termination = true;
        }
        if signalled {
            match reap(child) {
                Ok(Some(status)) => return Some(status),
                Ok(None) => {}
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) => return None,
            }
        } else {
            match observe(child) {
                Ok(true)
                    if messages
                        .is_some_and(VerificationSupervisorMessages::completed_naturally) =>
                {
                    return reap(child).ok().flatten();
                }
                Ok(true) => {
                    *forced_termination = true;
                    #[cfg(target_os = "macos")]
                    {
                        let signal = mac_signal_owned_group(child, child_id);
                        *group_signal_diagnostic = Some(signal.diagnostic());
                        if !signal.attempted() {
                            return None;
                        }
                    }
                    #[cfg(not(target_os = "macos"))]
                    {
                        let _ = group_signal_diagnostic;
                        terminate_descendants(child_id);
                    }
                    let _ = child.kill();
                    signalled = true;
                }
                Ok(false) => {}
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) => {
                    *forced_termination = true;
                    return None;
                }
            }
            if !signalled && Instant::now() >= signal_at {
                *forced_termination = true;
                match observe(child) {
                    Ok(_) => {
                        #[cfg(target_os = "macos")]
                        {
                            let signal = mac_signal_owned_group(child, child_id);
                            *group_signal_diagnostic = Some(signal.diagnostic());
                            if !signal.attempted() {
                                return None;
                            }
                        }
                        #[cfg(not(target_os = "macos"))]
                        {
                            let _ = group_signal_diagnostic;
                            terminate_descendants(child_id);
                        }
                        let _ = child.kill();
                        signalled = true;
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => return None,
                }
            }
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            *forced_termination = true;
            return None;
        }
        std::thread::sleep(Duration::from_millis(10).min(remaining));
    }
}

fn wait_supervisor_cleanup(
    child: &mut Child,
    child_id: u32,
    grace: Duration,
    forced_termination: &mut bool,
    messages: Option<&VerificationSupervisorMessages>,
) -> Option<std::process::ExitStatus> {
    wait_supervisor_cleanup_recording(
        child,
        child_id,
        grace,
        forced_termination,
        messages,
        &mut None,
    )
}

fn wait_supervisor_cleanup_recording(
    child: &mut Child,
    child_id: u32,
    grace: Duration,
    forced_termination: &mut bool,
    messages: Option<&VerificationSupervisorMessages>,
    group_signal_diagnostic: &mut Option<String>,
) -> Option<std::process::ExitStatus> {
    #[cfg(unix)]
    {
        wait_supervisor_cleanup_with_operations_recording(
            child,
            child_id,
            grace,
            forced_termination,
            messages,
            group_signal_diagnostic,
            SupervisorCleanupOperations {
                observe: observe_owned_supervisor_exit,
                reap: Child::try_wait,
            },
        )
    }
    #[cfg(not(unix))]
    {
        let _ = messages;
        let _ = group_signal_diagnostic;
        let deadline = Instant::now() + grace;
        loop {
            match child.try_wait() {
                Ok(Some(status)) => return Some(status),
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(10))
                }
                Ok(None) | Err(_) => {
                    *forced_termination = true;
                    terminate_descendants(child_id);
                    let _ = child.kill();
                    return child.wait().ok();
                }
            }
        }
    }
}

fn terminate_supervisor_worker(
    child: &mut Child,
    child_id: u32,
    grace: Duration,
    messages: Option<&VerificationSupervisorMessages>,
) -> bool {
    close_supervisor_input(child);
    let mut forced_termination = false;
    if wait_supervisor_cleanup(child, child_id, grace, &mut forced_termination, messages).is_none()
    {
        forced_termination = true;
        #[cfg(not(unix))]
        {
            terminate_descendants(child_id);
            let _ = child.kill();
            let _ = child.wait();
        }
    }
    forced_termination
}

fn failed_execution_outcome(
    started: Instant,
    timeout_seconds: u64,
    deadline_ms: u128,
    error: String,
) -> ExecutionOutcome {
    let cleanup_uncertainty = parse_uncertain_launch_error(&error);
    let message = if cleanup_uncertainty.is_some() {
        "verification supervisor cleanup could not be confirmed".to_owned()
    } else {
        error
    };
    let mut outcome = observer_failed_outcome(started, timeout_seconds, deadline_ms, message);
    if let Some(uncertainty) = cleanup_uncertainty {
        apply_cleanup_uncertainty(&mut outcome, uncertainty);
    }
    outcome.output_digest = execution_outcome_digest(&outcome);
    outcome
}

fn uncertain_launch_error(reason: &str, uncertainty: &CleanupUncertainty) -> String {
    let encoded = serde_json::to_string(uncertainty).unwrap_or_else(|_| {
        "{\"phase\":\"encode\",\"reason\":\"cleanup uncertainty encoding failed\",\"remainingPids\":[],\"remainingPidsTruncated\":false}".into()
    });
    format!("{CLEANUP_UNCERTAIN_LAUNCH_PREFIX}{encoded}\n{reason}")
}

fn parse_uncertain_launch_error(error: &str) -> Option<CleanupUncertainty> {
    let encoded = error.strip_prefix(CLEANUP_UNCERTAIN_LAUNCH_PREFIX)?;
    let (encoded, _) = encoded.split_once('\n').unwrap_or((encoded, ""));
    serde_json::from_str(encoded).ok()
}

fn parent_cleanup_uncertainty(phase: &str, reason: &str, known_pids: &[u32]) -> CleanupUncertainty {
    let mut pids = known_pids.to_vec();
    pids.sort_unstable();
    pids.dedup();
    let truncated = pids.len() > MAX_CLEANUP_REMAINING_PIDS;
    pids.truncate(MAX_CLEANUP_REMAINING_PIDS);
    CleanupUncertainty {
        phase: phase.to_owned(),
        reason: truncate_diagnostic(reason, MAX_CLEANUP_DIAGNOSTIC_BYTES / 2),
        remaining_pids: pids,
        remaining_pids_truncated: truncated,
    }
}

fn failed_cleanup_uncertain_outcome(
    started: Instant,
    timeout_seconds: u64,
    deadline_ms: u128,
    phase: &str,
    reason: &str,
    known_pids: &[u32],
) -> ExecutionOutcome {
    let mut outcome = observer_failed_outcome(
        started,
        timeout_seconds,
        deadline_ms,
        "verification supervisor cleanup could not be confirmed".into(),
    );
    apply_cleanup_uncertainty(
        &mut outcome,
        parent_cleanup_uncertainty(phase, reason, known_pids),
    );
    outcome
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct OutputIdentity<'a> {
    success: bool,
    exit_code: Option<i32>,
    termination_signal: Option<i32>,
    stdout: &'a [u8],
    stderr: &'a [u8],
    stdout_truncated: bool,
    stderr_truncated: bool,
    timed_out: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    task_output_capture: Option<&'a TaskOutputCaptureRecord>,
}

struct StreamCapture {
    bytes: Vec<u8>,
    truncated: bool,
    failed: bool,
    timed_out: bool,
    task_sink: Option<TaskOutputSink>,
    task_output: Option<CapturedOutputStream>,
}

struct PreparedTaskOutputCapture {
    max_bytes: u64,
    stdout: File,
    stderr: File,
    reserved_bytes: Arc<AtomicU64>,
}

struct TaskOutputSink {
    file: Option<File>,
    max_bytes: u64,
    reserved_bytes: Arc<AtomicU64>,
    bytes_written: u64,
    hasher: Sha256,
    failure: Option<String>,
}

impl PreparedTaskOutputCapture {
    fn into_sinks(self) -> (TaskOutputSink, TaskOutputSink) {
        let make_sink = |file| TaskOutputSink {
            file: Some(file),
            max_bytes: self.max_bytes,
            reserved_bytes: Arc::clone(&self.reserved_bytes),
            bytes_written: 0,
            hasher: Sha256::new(),
            failure: None,
        };
        (make_sink(self.stdout), make_sink(self.stderr))
    }

    fn finish_without_spawn(self, reason: &str) -> TaskOutputCaptureRecord {
        let max_bytes = self.max_bytes;
        let (mut stdout, mut stderr) = self.into_sinks();
        stdout.failure = Some(reason.to_owned());
        stderr.failure = Some(reason.to_owned());
        let stdout = stdout.finish(false);
        let stderr = stderr.finish(false);
        TaskOutputCaptureRecord {
            max_bytes,
            complete: false,
            stdout,
            stderr,
        }
    }
}

impl TaskOutputSink {
    fn capture(&mut self, bytes: &[u8]) {
        if self.failure.is_some() || bytes.is_empty() {
            return;
        }
        let accepted = reserve_task_output_bytes(&self.reserved_bytes, self.max_bytes, bytes.len());
        if accepted < bytes.len() {
            self.failure = Some("task output capture exceeded its byte budget".into());
        }
        if accepted == 0 {
            return;
        }
        let Some(file) = self.file.as_mut() else {
            self.failure = Some("task output capture file is unavailable".into());
            return;
        };
        if let Err(error) = file.write_all(&bytes[..accepted]) {
            self.failure = Some(format!("write task output capture: {error}"));
            return;
        }
        self.hasher.update(&bytes[..accepted]);
        self.bytes_written = self.bytes_written.saturating_add(accepted as u64);
    }

    fn finish(mut self, stream_complete: bool) -> CapturedOutputStream {
        if !stream_complete {
            self.failure
                .get_or_insert_with(|| "task output stream did not close cleanly".into());
        }
        if let Some(file) = self.file.as_mut() {
            if let Err(error) = file.flush() {
                self.failure
                    .get_or_insert_with(|| format!("flush task output capture: {error}"));
            }
            if let Err(error) = file.sync_all() {
                self.failure
                    .get_or_insert_with(|| format!("sync task output capture: {error}"));
            }
        }
        if let Some(file) = self.file.take()
            && let Err(error) = close_task_output_file(file)
        {
            self.failure
                .get_or_insert_with(|| format!("close task output capture: {error}"));
        }
        let complete = stream_complete && self.failure.is_none();
        CapturedOutputStream {
            bytes_written: self.bytes_written,
            sha256: format!("{:x}", self.hasher.finalize()),
            complete,
            failure: self.failure,
        }
    }
}

fn reserve_task_output_bytes(reserved: &AtomicU64, maximum: u64, requested: usize) -> usize {
    let requested = u64::try_from(requested).unwrap_or(u64::MAX);
    loop {
        let current = reserved.load(Ordering::Acquire);
        let accepted = requested.min(maximum.saturating_sub(current));
        if accepted == 0 {
            return 0;
        }
        if reserved
            .compare_exchange_weak(
                current,
                current.saturating_add(accepted),
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .is_ok()
        {
            return usize::try_from(accepted).unwrap_or(usize::MAX);
        }
    }
}

fn prepare_task_output_capture(
    config: &SupervisorTaskOutputCapture,
    node_id: &str,
) -> Result<PreparedTaskOutputCapture, String> {
    if config.max_bytes == 0 || config.max_bytes > MAX_TASK_OUTPUT_CAPTURE_BYTES {
        return Err("task output capture byte budget is outside the supported range".into());
    }
    if !config.directory.is_absolute() {
        return Err("task output capture directory must be absolute".into());
    }
    let metadata = std::fs::symlink_metadata(&config.directory)
        .map_err(|error| format!("inspect task output capture directory: {error}"))?;
    if !metadata.is_dir() || metadata.file_type().is_symlink() {
        return Err("task output capture directory is not a regular directory".into());
    }
    let directory = config
        .directory
        .canonicalize()
        .map_err(|error| format!("resolve task output capture directory: {error}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let metadata = std::fs::metadata(&directory)
            .map_err(|error| format!("inspect resolved task output directory: {error}"))?;
        if metadata.uid() != unsafe { libc::geteuid() } || metadata.mode() & 0o022 != 0 {
            return Err("task output capture directory is not privately owned".into());
        }
    }
    let (stdout_path, stderr_path) = task_output_capture_paths(&directory, node_id);
    let stdout = create_task_output_file(&stdout_path)
        .map_err(|error| format!("create task stdout capture: {error}"))?;
    let stderr = match create_task_output_file(&stderr_path) {
        Ok(file) => file,
        Err(error) => {
            let close_result = close_task_output_file(stdout);
            let remove_result = std::fs::remove_file(&stdout_path);
            let cleanup = match (close_result, remove_result) {
                (Ok(()), Ok(())) => String::new(),
                (Err(close_error), Ok(())) => format!("; stdout close failed: {close_error}"),
                (Ok(()), Err(remove_error)) => format!("; stdout cleanup failed: {remove_error}"),
                (Err(close_error), Err(remove_error)) => {
                    format!(
                        "; stdout close failed: {close_error}; stdout cleanup failed: {remove_error}"
                    )
                }
            };
            return Err(format!("create task stderr capture: {error}{cleanup}"));
        }
    };
    Ok(PreparedTaskOutputCapture {
        max_bytes: config.max_bytes,
        stdout,
        stderr,
        reserved_bytes: Arc::new(AtomicU64::new(0)),
    })
}

fn create_task_output_file(path: &Path) -> std::io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

fn close_task_output_file(file: File) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::fd::IntoRawFd;
        let descriptor = file.into_raw_fd();
        if unsafe { libc::close(descriptor) } == -1 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    }
    #[cfg(windows)]
    {
        use std::os::windows::io::IntoRawHandle;
        let handle = file.into_raw_handle();
        if unsafe { windows_sys::Win32::Foundation::CloseHandle(handle.cast()) } == 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    }
    #[cfg(not(any(unix, windows)))]
    {
        drop(file);
        Ok(())
    }
}

fn task_capture_setup_failed_outcome(
    started: Instant,
    timeout_seconds: u64,
    deadline_ms: u128,
    max_bytes: u64,
    error: String,
) -> ExecutionOutcome {
    let empty_hash = format!("{:x}", Sha256::new().finalize());
    let failed_stream = || CapturedOutputStream {
        bytes_written: 0,
        sha256: empty_hash.clone(),
        complete: false,
        failure: Some(error.clone()),
    };
    ExecutionOutcome {
        spawned: false,
        passed: false,
        exit_code: None,
        termination_signal: None,
        stdout: Vec::new(),
        stderr: error.clone().into_bytes(),
        stdout_truncated: false,
        stderr_truncated: false,
        output_digest: None,
        output_truncated: false,
        timed_out: false,
        elapsed_ms: started.elapsed().as_millis(),
        timeout_seconds,
        deadline_ms,
        cleanup_uncertain: None,
        task_output_capture: Some(TaskOutputCaptureRecord {
            max_bytes,
            stdout: failed_stream(),
            stderr: failed_stream(),
            complete: false,
        }),
    }
}

fn combine_task_output_capture(
    max_bytes: u64,
    stdout: &StreamCapture,
    stderr: &StreamCapture,
) -> TaskOutputCaptureRecord {
    let incomplete_stream = || CapturedOutputStream {
        bytes_written: 0,
        sha256: format!("{:x}", Sha256::new().finalize()),
        complete: false,
        failure: Some("task output stream capture did not finish".into()),
    };
    let stdout = stdout.task_output.clone().unwrap_or_else(incomplete_stream);
    let stderr = stderr.task_output.clone().unwrap_or_else(incomplete_stream);
    let complete = stdout.complete && stderr.complete;
    TaskOutputCaptureRecord {
        max_bytes,
        stdout,
        stderr,
        complete,
    }
}

fn validate_task_output_capture_record(record: &TaskOutputCaptureRecord) -> Result<(), String> {
    if record.max_bytes == 0 || record.max_bytes > MAX_TASK_OUTPUT_CAPTURE_BYTES {
        return Err("verification supervisor task output budget is invalid".into());
    }
    let total_bytes = record
        .stdout
        .bytes_written
        .checked_add(record.stderr.bytes_written)
        .ok_or_else(|| "verification supervisor task output byte count overflowed".to_owned())?;
    if total_bytes > record.max_bytes {
        return Err("verification supervisor task output exceeded its byte budget".into());
    }
    for stream in [&record.stdout, &record.stderr] {
        if stream.sha256.len() != 64
            || !stream
                .sha256
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        {
            return Err("verification supervisor task output digest is invalid".into());
        }
        if stream.complete == stream.failure.is_some() {
            return Err("verification supervisor task output completion is inconsistent".into());
        }
    }
    if record.complete != (record.stdout.complete && record.stderr.complete) {
        return Err(
            "verification supervisor task output completion does not match its streams".into(),
        );
    }
    Ok(())
}

fn finish_stream_capture(mut capture: StreamCapture) -> StreamCapture {
    if let Some(sink) = capture.task_sink.take() {
        capture.task_output = Some(sink.finish(!capture.failed));
    }
    capture
}

struct CaptureWorker {
    receiver: mpsc::Receiver<StreamCapture>,
    cancel: mpsc::Sender<()>,
}

fn execute_captured(
    command: &VerificationCommand,
    observer: Option<&ProcessObserver>,
    process_start_gate: Option<&ProcessStartGate>,
) -> ExecutionOutcome {
    execute_captured_inner(
        command,
        observer,
        process_start_gate,
        None,
        None,
        None,
        None,
    )
}

fn execute_captured_inner(
    command: &VerificationCommand,
    observer: Option<&ProcessObserver>,
    process_start_gate: Option<&ProcessStartGate>,
    cancellation: Option<&AtomicBool>,
    mut on_started: Option<&mut dyn FnMut(u32) -> Result<(), String>>,
    task_output_capture: Option<&SupervisorTaskOutputCapture>,
    retained_child: Option<&mut Option<Child>>,
) -> ExecutionOutcome {
    #[cfg(not(target_os = "macos"))]
    let _ = retained_child;
    let started = Instant::now();
    let timeout_seconds = command.timeout_seconds;
    let timeout = command.timeout();
    let deadline_ms = unix_epoch_millis().saturating_add(timeout.as_nanos().div_ceil(1_000_000));
    let mut prepared_task_capture = match task_output_capture {
        Some(config) => match prepare_task_output_capture(config, &command.id) {
            Ok(prepared) => Some(prepared),
            Err(error) => {
                return task_capture_setup_failed_outcome(
                    started,
                    timeout_seconds,
                    deadline_ms,
                    config.max_bytes,
                    error,
                );
            }
        },
        None => None,
    };
    let mut process = Command::new(&command.program);
    if command.clear_environment {
        process.env_clear();
    }
    process
        .args(&command.args)
        .envs(command.environment.iter().cloned())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    if cancellation.is_some() {
        process.stdin(Stdio::null());
    }
    if let Some(current_dir) = &command.current_dir {
        process.current_dir(current_dir);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        process.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use windows_sys::Win32::System::Threading::CREATE_SUSPENDED;
        process.creation_flags(CREATE_SUSPENDED);
    }
    let mut spawn = || process.spawn().map_err(|error| error.to_string());
    let child = match process_start_gate {
        Some(gate) => gate(&command.id, &mut spawn),
        None => spawn(),
    };
    let mut child = match child {
        Ok(child) => child,
        Err(error) => {
            if std::env::var_os("AI_COCKPIT_DEBUG_SPAWN").is_some() {
                eprintln!(
                    "ai-cockpit process start rejected for {:?}: {error}",
                    command.program
                );
            }
            return ExecutionOutcome {
                spawned: false,
                passed: false,
                exit_code: None,
                termination_signal: None,
                stdout: Vec::new(),
                stderr: error.into_bytes(),
                stdout_truncated: false,
                stderr_truncated: false,
                output_digest: None,
                output_truncated: false,
                timed_out: false,
                elapsed_ms: started.elapsed().as_millis(),
                timeout_seconds,
                deadline_ms,
                cleanup_uncertain: None,
                task_output_capture: prepared_task_capture.take().map(|capture| {
                    capture.finish_without_spawn("verification command did not start")
                }),
            };
        }
    };
    let child_id = child.id();
    let mut group_signal_diagnostic = None;
    #[cfg(target_os = "macos")]
    mac_register_spawned_child(&child);
    #[cfg(windows)]
    let process_tree = match WindowsProcessTree::attach(&child) {
        Some(tree) => tree,
        None => {
            let _ = child.kill();
            let _ = child.wait();
            return ExecutionOutcome {
                spawned: true,
                passed: false,
                exit_code: None,
                termination_signal: None,
                stdout: Vec::new(),
                stderr: Vec::new(),
                stdout_truncated: false,
                stderr_truncated: false,
                output_digest: None,
                output_truncated: false,
                timed_out: false,
                elapsed_ms: started.elapsed().as_millis(),
                timeout_seconds,
                deadline_ms,
                cleanup_uncertain: None,
                task_output_capture: prepared_task_capture.take().map(|capture| {
                    capture.finish_without_spawn("verification process-tree supervision failed")
                }),
            };
        }
    };
    #[cfg(windows)]
    if !resume_suspended_process(&child) {
        drop(process_tree);
        let _ = child.kill();
        let _ = child.wait();
        return ExecutionOutcome {
            spawned: true,
            passed: false,
            exit_code: None,
            termination_signal: None,
            stdout: Vec::new(),
            stderr: Vec::new(),
            stdout_truncated: false,
            stderr_truncated: false,
            output_digest: None,
            output_truncated: false,
            timed_out: false,
            elapsed_ms: started.elapsed().as_millis(),
            timeout_seconds,
            deadline_ms,
            cleanup_uncertain: None,
            task_output_capture: prepared_task_capture.take().map(|capture| {
                capture.finish_without_spawn("verification process could not be resumed")
            }),
        };
    }
    if let Some(on_started) = on_started.as_mut()
        && let Err(error) = on_started(child_id)
    {
        let identity_confirmed =
            terminate_process_tree(&mut child, child_id, &mut group_signal_diagnostic);
        #[cfg(target_os = "macos")]
        let direct_reaped =
            mac_reap_owned_child_bounded(&mut child, &mut group_signal_diagnostic).is_some();
        #[cfg(not(target_os = "macos"))]
        let direct_reaped = !identity_confirmed || child.wait().is_ok();
        #[cfg(windows)]
        drop(process_tree);
        if !identity_confirmed || !direct_reaped {
            let mut outcome = failed_cleanup_uncertain_outcome(
                started,
                timeout_seconds,
                deadline_ms,
                if identity_confirmed {
                    "direct_child_reap_unconfirmed"
                } else {
                    "child_identity_unconfirmed"
                },
                &error,
                &[child_id],
            );
            outcome.task_output_capture = prepared_task_capture.take().map(|capture| {
                capture.finish_without_spawn("verification command failed during startup")
            });
            return with_mac_group_signal_diagnostic(outcome, group_signal_diagnostic.as_deref());
        }
        let mut outcome = observer_failed_outcome(started, timeout_seconds, deadline_ms, error);
        outcome.task_output_capture = prepared_task_capture.take().map(|capture| {
            capture.finish_without_spawn("verification command failed during startup")
        });
        return with_mac_group_signal_diagnostic(outcome, group_signal_diagnostic.as_deref());
    }
    if let Some(observer) = observer
        && let Err(error) = observer(&command.id, child_id, true)
    {
        let identity_confirmed =
            terminate_process_tree(&mut child, child_id, &mut group_signal_diagnostic);
        #[cfg(target_os = "macos")]
        let direct_reaped =
            mac_reap_owned_child_bounded(&mut child, &mut group_signal_diagnostic).is_some();
        #[cfg(not(target_os = "macos"))]
        let direct_reaped = !identity_confirmed || child.wait().is_ok();
        let _ = observer(&command.id, child_id, false);
        #[cfg(windows)]
        drop(process_tree);
        if !identity_confirmed || !direct_reaped {
            let mut outcome = failed_cleanup_uncertain_outcome(
                started,
                timeout_seconds,
                deadline_ms,
                if identity_confirmed {
                    "direct_child_reap_unconfirmed"
                } else {
                    "child_identity_unconfirmed"
                },
                &error,
                &[child_id],
            );
            outcome.task_output_capture = prepared_task_capture.take().map(|capture| {
                capture.finish_without_spawn("verification command failed during observation")
            });
            return with_mac_group_signal_diagnostic(outcome, group_signal_diagnostic.as_deref());
        }
        let mut outcome = observer_failed_outcome(started, timeout_seconds, deadline_ms, error);
        outcome.task_output_capture = prepared_task_capture.take().map(|capture| {
            capture.finish_without_spawn("verification command failed during observation")
        });
        return with_mac_group_signal_diagnostic(outcome, group_signal_diagnostic.as_deref());
    }
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let (stdout_sink, stderr_sink) = prepared_task_capture
        .take()
        .map(PreparedTaskOutputCapture::into_sinks)
        .map_or((None, None), |(stdout, stderr)| {
            (Some(stdout), Some(stderr))
        });
    let stdout_worker = stdout.map(|stream| capture_stream_async(stream, stdout_sink));
    let stderr_worker = stderr.map(|stream| capture_stream_async(stream, stderr_sink));
    let deadline = Instant::now() + timeout;
    let (status, mut timed_out) = loop {
        #[cfg(target_os = "macos")]
        let observed = mac_owned_child_poll(&mut child, child_id, &mut group_signal_diagnostic);
        #[cfg(not(target_os = "macos"))]
        let observed = child.try_wait();
        match observed {
            Ok(Some(status)) => break (Some(status), false),
            Ok(None) if cancellation.is_some_and(|flag| flag.load(Ordering::Acquire)) => {
                let identity_confirmed =
                    terminate_process_tree(&mut child, child_id, &mut group_signal_diagnostic);
                #[cfg(target_os = "macos")]
                let status = mac_reap_owned_child_bounded(&mut child, &mut group_signal_diagnostic);
                #[cfg(not(target_os = "macos"))]
                let status = identity_confirmed.then(|| child.wait().ok()).flatten();
                #[cfg(target_os = "macos")]
                let _ = identity_confirmed;
                break (status, false);
            }
            Ok(None) if composition::owner_interruption_signal().is_some() => {
                let identity_confirmed =
                    terminate_process_tree(&mut child, child_id, &mut group_signal_diagnostic);
                #[cfg(target_os = "macos")]
                let status = mac_reap_owned_child_bounded(&mut child, &mut group_signal_diagnostic);
                #[cfg(not(target_os = "macos"))]
                let status = identity_confirmed.then(|| child.wait().ok()).flatten();
                #[cfg(target_os = "macos")]
                let _ = identity_confirmed;
                break (status, false);
            }
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
            Ok(None) => {
                let identity_confirmed =
                    terminate_process_tree(&mut child, child_id, &mut group_signal_diagnostic);
                #[cfg(target_os = "macos")]
                let status = mac_reap_owned_child_bounded(&mut child, &mut group_signal_diagnostic);
                #[cfg(not(target_os = "macos"))]
                let status = identity_confirmed.then(|| child.wait().ok()).flatten();
                #[cfg(target_os = "macos")]
                let _ = identity_confirmed;
                break (status, true);
            }
            Err(_) => {
                terminate_process_tree(&mut child, child_id, &mut group_signal_diagnostic);
                #[cfg(target_os = "macos")]
                let status = mac_reap_owned_child_bounded(&mut child, &mut group_signal_diagnostic);
                #[cfg(not(target_os = "macos"))]
                let status = None;
                break (status, false);
            }
        }
    };
    #[cfg(windows)]
    drop(process_tree);
    #[cfg(not(target_os = "macos"))]
    terminate_descendants(child_id);
    let stdout = receive_capture(stdout_worker);
    let stderr = receive_capture(stderr_worker);
    let task_output_capture = task_output_capture
        .map(|capture| combine_task_output_capture(capture.max_bytes, &stdout, &stderr));
    let observer_error = observer.and_then(|observer| observer(&command.id, child_id, false).err());
    let mut stderr_bytes = stderr.bytes;
    append_observer_error(&mut stderr_bytes, observer_error.as_deref());
    let group_signal_truncated =
        append_mac_group_signal_diagnostic(&mut stderr_bytes, group_signal_diagnostic.as_deref());
    let capture_timed_out = stdout.timed_out || stderr.timed_out;
    if capture_timed_out {
        timed_out = true;
    }
    let Some(status) = status else {
        let outcome = ExecutionOutcome {
            spawned: true,
            passed: false,
            exit_code: None,
            termination_signal: None,
            stdout: stdout.bytes,
            stderr: stderr_bytes,
            stdout_truncated: stdout.truncated,
            stderr_truncated: stderr.truncated || group_signal_truncated,
            output_digest: None,
            output_truncated: stdout.truncated || stderr.truncated || group_signal_truncated,
            timed_out,
            elapsed_ms: started.elapsed().as_millis(),
            timeout_seconds,
            deadline_ms,
            cleanup_uncertain: None,
            task_output_capture,
        };
        #[cfg(target_os = "macos")]
        let mut outcome = outcome;
        #[cfg(target_os = "macos")]
        apply_cleanup_uncertainty(
            &mut outcome,
            CleanupUncertainty {
                phase: "mac_direct_child_reap_unconfirmed".into(),
                reason: "The directly owned child was not confirmed reaped within bounded grace; it may still be running, and a terminated supervisor does not transfer its Child handle".into(),
                remaining_pids: Vec::new(),
                remaining_pids_truncated: false,
            },
        );
        #[cfg(target_os = "macos")]
        if let Some(slot) = retained_child {
            *slot = Some(child);
        }
        return outcome;
    };
    let termination_signal = status_termination_signal(&status);
    if stdout.failed || stderr.failed {
        let outcome = ExecutionOutcome {
            spawned: true,
            passed: false,
            exit_code: (!timed_out).then(|| status.code()).flatten(),
            termination_signal,
            stdout: stdout.bytes,
            stderr: stderr_bytes,
            stdout_truncated: stdout.truncated,
            stderr_truncated: stderr.truncated || group_signal_truncated,
            output_digest: None,
            output_truncated: stdout.truncated || stderr.truncated || group_signal_truncated,
            timed_out,
            elapsed_ms: started.elapsed().as_millis(),
            timeout_seconds,
            deadline_ms,
            cleanup_uncertain: None,
            task_output_capture,
        };
        #[cfg(target_os = "macos")]
        let mut outcome = outcome;
        #[cfg(target_os = "macos")]
        if capture_timed_out {
            apply_cleanup_uncertainty(
                &mut outcome,
                CleanupUncertainty {
                    phase: "mac_capture_pipe_owner_unknown".into(),
                    reason: "A descendant may still hold a capture pipe after the directly owned child was reaped; descendant closure cannot be proved".into(),
                    remaining_pids: Vec::new(),
                    remaining_pids_truncated: false,
                },
            );
        }
        return outcome;
    }
    let capture_complete = task_output_capture
        .as_ref()
        .is_none_or(|capture| capture.complete);
    let identity = OutputIdentity {
        success: status.success()
            && !timed_out
            && observer_error.is_none()
            && capture_complete
            && (!cfg!(target_os = "macos")
                || task_output_capture.is_some()
                || (!stdout.truncated && !stderr.truncated)),
        exit_code: status.code(),
        termination_signal,
        stdout: &stdout.bytes,
        stderr: &stderr_bytes,
        stdout_truncated: stdout.truncated,
        stderr_truncated: stderr.truncated || group_signal_truncated,
        timed_out,
        task_output_capture: task_output_capture.as_ref(),
    };
    let output_digest = serde_json::to_vec(&identity)
        .ok()
        .map(|bytes| Digest::sha256_bytes(&bytes).to_string());
    ExecutionOutcome {
        spawned: true,
        passed: status.success()
            && !timed_out
            && observer_error.is_none()
            && capture_complete
            && (!cfg!(target_os = "macos")
                || task_output_capture.is_some()
                || (!stdout.truncated && !stderr.truncated)),
        exit_code: (!timed_out).then(|| status.code()).flatten(),
        termination_signal,
        stdout: stdout.bytes,
        stderr: stderr_bytes,
        stdout_truncated: stdout.truncated,
        stderr_truncated: stderr.truncated || group_signal_truncated,
        output_digest,
        output_truncated: stdout.truncated || stderr.truncated || group_signal_truncated,
        timed_out,
        elapsed_ms: started.elapsed().as_millis(),
        timeout_seconds,
        deadline_ms,
        cleanup_uncertain: None,
        task_output_capture,
    }
}

fn observer_failed_outcome(
    started: Instant,
    timeout_seconds: u64,
    deadline_ms: u128,
    error: String,
) -> ExecutionOutcome {
    let mut stderr = Vec::new();
    append_observer_error(&mut stderr, Some(&error));
    ExecutionOutcome {
        spawned: true,
        passed: false,
        exit_code: None,
        termination_signal: None,
        stdout: Vec::new(),
        stderr,
        stdout_truncated: false,
        stderr_truncated: false,
        output_digest: None,
        output_truncated: false,
        timed_out: false,
        elapsed_ms: started.elapsed().as_millis(),
        timeout_seconds,
        deadline_ms,
        cleanup_uncertain: None,
        task_output_capture: None,
    }
}

#[cfg(unix)]
fn status_termination_signal(status: &std::process::ExitStatus) -> Option<i32> {
    use std::os::unix::process::ExitStatusExt;

    status.signal()
}

#[cfg(not(unix))]
fn status_termination_signal(_status: &std::process::ExitStatus) -> Option<i32> {
    None
}

fn append_observer_error(stderr: &mut Vec<u8>, error: Option<&str>) {
    let Some(error) = error else {
        return;
    };
    let prefix = b"\nprocess_observer_failed: ";
    let remaining = MAX_CAPTURE_BYTES_PER_STREAM.saturating_sub(stderr.len());
    stderr.extend_from_slice(&prefix[..prefix.len().min(remaining)]);
    let remaining = MAX_CAPTURE_BYTES_PER_STREAM.saturating_sub(stderr.len());
    stderr.extend_from_slice(&error.as_bytes()[..error.len().min(remaining)]);
}

fn append_mac_group_signal_diagnostic(stderr: &mut Vec<u8>, diagnostic: Option<&str>) -> bool {
    let Some(diagnostic) = diagnostic else {
        return false;
    };
    let marker = b"\nmac_original_group_signal: ";
    let reserve = marker.len().saturating_add(diagnostic.len());
    let keep = MAX_CAPTURE_BYTES_PER_STREAM.saturating_sub(reserve);
    let truncated = stderr.len() > keep;
    stderr.truncate(keep);
    stderr.extend_from_slice(marker);
    stderr.extend_from_slice(diagnostic.as_bytes());
    truncated
}

fn with_mac_group_signal_diagnostic(
    mut outcome: ExecutionOutcome,
    diagnostic: Option<&str>,
) -> ExecutionOutcome {
    if diagnostic.is_none() {
        return outcome;
    }
    outcome.stderr_truncated |= append_mac_group_signal_diagnostic(&mut outcome.stderr, diagnostic);
    outcome.output_truncated |= outcome.stderr_truncated;
    if outcome.output_digest.is_some() {
        outcome.output_digest = execution_outcome_digest(&outcome);
    }
    outcome
}

fn terminate_process_tree(
    child: &mut std::process::Child,
    child_id: u32,
    group_signal_diagnostic: &mut Option<String>,
) -> bool {
    #[cfg(target_os = "macos")]
    {
        mac_terminate_owned_tree_with(child, child_id, group_signal_diagnostic, |pid| {
            let returned = unsafe { libc::kill(-(pid as libc::pid_t), libc::SIGKILL) };
            let errno = (returned == -1)
                .then(|| std::io::Error::last_os_error().raw_os_error())
                .flatten();
            (returned, errno)
        })
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = group_signal_diagnostic;
        terminate_descendants(child_id);
        let _ = child.kill();
        true
    }
}

#[cfg(target_os = "macos")]
fn mac_terminate_owned_tree_with(
    child: &mut Child,
    child_id: u32,
    group_signal_diagnostic: &mut Option<String>,
    signal: impl FnMut(u32) -> (i32, Option<i32>),
) -> bool {
    mac_terminate_owned_tree_with_operations(
        child,
        child_id,
        group_signal_diagnostic,
        signal,
        Child::kill,
    )
}

#[cfg(target_os = "macos")]
fn mac_terminate_owned_tree_with_operations(
    child: &mut Child,
    child_id: u32,
    group_signal_diagnostic: &mut Option<String>,
    signal: impl FnMut(u32) -> (i32, Option<i32>),
    mut direct_kill: impl FnMut(&mut Child) -> std::io::Result<()>,
) -> bool {
    let result = mac_signal_owned_group_with(child, child_id, signal);
    *group_signal_diagnostic = Some(result.diagnostic());
    if !result.attempted() {
        return false;
    }
    let detail = match direct_kill(child) {
        Ok(()) => "attempted=true result=ok".into(),
        Err(error) => format!(
            "attempted=true result=error errno={:?} kind={:?}",
            error.raw_os_error(),
            error.kind()
        ),
    };
    *group_signal_diagnostic = Some(format!(
        "{}; direct_child_kill: {detail}",
        result.diagnostic()
    ));
    true
}

#[cfg(target_os = "macos")]
fn mac_reap_owned_child_bounded_with(
    child: &mut Child,
    grace: Duration,
    mut reap: impl FnMut(&mut Child) -> std::io::Result<Option<std::process::ExitStatus>>,
) -> std::io::Result<Option<std::process::ExitStatus>> {
    let deadline = Instant::now() + grace;
    loop {
        match reap(child) {
            Ok(Some(status)) => return Ok(Some(status)),
            Ok(None) => {}
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Ok(None);
        }
        std::thread::sleep(Duration::from_millis(10).min(remaining));
    }
}

#[cfg(target_os = "macos")]
fn mac_reap_owned_child_bounded(
    child: &mut Child,
    diagnostic: &mut Option<String>,
) -> Option<std::process::ExitStatus> {
    let observed =
        mac_reap_owned_child_bounded_with(child, SUPERVISOR_PROTOCOL_CLOSE_GRACE, Child::try_wait);
    let (status, detail) = match observed {
        Ok(Some(status)) => (Some(status), "confirmed_reaped".into()),
        Ok(None) => (None, "unconfirmed_deadline".into()),
        Err(error) => (
            None,
            format!(
                "observation_error errno={:?} kind={:?}",
                error.raw_os_error(),
                error.kind()
            ),
        ),
    };
    let prior = diagnostic.take().unwrap_or_else(|| "not_attempted".into());
    *diagnostic = Some(format!("{prior}; direct_child_reap: {detail}"));
    status
}

#[cfg(target_os = "macos")]
fn mac_owned_child_poll(
    child: &mut std::process::Child,
    child_id: u32,
    group_signal_diagnostic: &mut Option<String>,
) -> std::io::Result<Option<std::process::ExitStatus>> {
    let exited = supervisor_pipe::observe_owned_child_exit(child)?;
    mac_reject_known_identity_change(child)?;
    if exited {
        *group_signal_diagnostic = Some(mac_signal_owned_group(child, child_id).diagnostic());
        Ok(mac_reap_owned_child_bounded(child, group_signal_diagnostic))
    } else {
        Ok(None)
    }
}

fn unix_epoch_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_millis())
}

pub fn validate_timeout_seconds(timeout_seconds: u64, command: &str) -> Result<(), ExecutionError> {
    if (1..=MAX_ALLOWED_EXECUTION_SECONDS).contains(&timeout_seconds) {
        return Ok(());
    }
    Err(ExecutionError::InvalidTimeout {
        command: command.into(),
        timeout_seconds,
        max_seconds: MAX_ALLOWED_EXECUTION_SECONDS,
    })
}

fn common_timeout_seconds(commands: &[PlannedVerificationCommand]) -> Option<u64> {
    let first = commands.first()?.command.timeout_seconds;
    commands
        .iter()
        .all(|entry| entry.command.timeout_seconds == first)
        .then_some(first)
}

#[cfg(all(unix, not(target_os = "macos")))]
fn terminate_descendants(child_id: u32) {
    unsafe {
        libc::kill(-(child_id as i32), libc::SIGKILL);
    }
}

#[cfg(not(unix))]
fn terminate_descendants(_child_id: u32) {}

#[cfg(windows)]
pub struct WindowsProcessTree(windows_sys::Win32::Foundation::HANDLE);

#[cfg(windows)]
impl WindowsProcessTree {
    fn attach(child: &std::process::Child) -> Option<Self> {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
            SetInformationJobObject,
        };

        let job = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if job.is_null() {
            return None;
        }
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let configured = unsafe {
            SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                std::mem::size_of_val(&limits) as u32,
            )
        };
        let assigned = configured != 0
            && unsafe { AssignProcessToJobObject(job, child.as_raw_handle().cast()) } != 0;
        if assigned {
            Some(Self(job))
        } else {
            unsafe {
                windows_sys::Win32::Foundation::CloseHandle(job);
            }
            None
        }
    }
}

#[cfg(windows)]
impl Drop for WindowsProcessTree {
    fn drop(&mut self) {
        unsafe {
            windows_sys::Win32::Foundation::CloseHandle(self.0);
        }
    }
}

#[cfg(windows)]
pub fn spawn_owned_windows_command(
    command: &mut std::process::Command,
) -> std::io::Result<(std::process::Child, WindowsProcessTree)> {
    use std::os::windows::process::CommandExt;
    use windows_sys::Win32::System::Threading::CREATE_SUSPENDED;
    let mut child = command.creation_flags(CREATE_SUSPENDED).spawn()?;
    let tree = WindowsProcessTree::attach(&child);
    match tree {
        Some(tree) if resume_suspended_process(&child) => Ok((child, tree)),
        _ => {
            let _ = child.kill();
            let _ = child.wait();
            Err(std::io::Error::other(
                "could not start an owned Windows command",
            ))
        }
    }
}

#[cfg(windows)]
pub fn wait_owned_windows_command(
    command: &mut std::process::Command,
    interrupted: impl Fn() -> bool,
) -> std::io::Result<std::process::ExitStatus> {
    check_windows_command_interrupted(&interrupted)?;
    let (child, job) = spawn_owned_windows_command(command)?;
    wait_owned_windows_child(child, job, interrupted)
}

#[cfg(windows)]
fn check_windows_command_interrupted(interrupted: impl Fn() -> bool) -> std::io::Result<()> {
    if interrupted() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::Interrupted,
            "owned Windows command interrupted",
        ));
    }
    Ok(())
}

#[cfg(windows)]
pub fn wait_owned_windows_child(
    mut child: std::process::Child,
    job: WindowsProcessTree,
    interrupted: impl Fn() -> bool,
) -> std::io::Result<std::process::ExitStatus> {
    loop {
        if let Err(error) = check_windows_command_interrupted(&interrupted) {
            drop(job);
            child.wait()?;
            return Err(error);
        }
        if let Some(status) = child.try_wait()? {
            drop(job);
            check_windows_command_interrupted(interrupted)?;
            return Ok(status);
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

#[cfg(windows)]
pub fn output_owned_windows_command(
    command: &mut std::process::Command,
    interrupted: impl Fn() -> bool,
) -> std::io::Result<std::process::Output> {
    use std::{
        io::{self, Read},
        process::{Output, Stdio},
    };
    check_windows_command_interrupted(&interrupted)?;
    let (mut child, job) = spawn_owned_windows_command(
        command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped()),
    )?;
    let mut stdout = child
        .stdout
        .take()
        .ok_or_else(|| io::Error::other("missing owned process stdout"))?;
    let mut stderr = child
        .stderr
        .take()
        .ok_or_else(|| io::Error::other("missing owned process stderr"))?;
    std::thread::scope(|scope| {
        let read_out = scope.spawn(move || {
            let mut bytes = Vec::new();
            stdout.read_to_end(&mut bytes)?;
            Ok::<_, io::Error>(bytes)
        });
        let read_err = scope.spawn(move || {
            let mut bytes = Vec::new();
            stderr.read_to_end(&mut bytes)?;
            Ok::<_, io::Error>(bytes)
        });
        let status = wait_owned_windows_child(child, job, interrupted);
        let stdout = read_out
            .join()
            .map_err(|_| io::Error::other("owned stdout reader panicked"))??;
        let stderr = read_err
            .join()
            .map_err(|_| io::Error::other("owned stderr reader panicked"))??;
        Ok(Output {
            status: status?,
            stdout,
            stderr,
        })
    })
}

#[cfg(windows)]
fn resume_suspended_process(child: &std::process::Child) -> bool {
    use windows_sys::Win32::{
        Foundation::{CloseHandle, INVALID_HANDLE_VALUE},
        System::{
            Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First,
                Thread32Next,
            },
            Threading::{OpenThread, ResumeThread, THREAD_SUSPEND_RESUME},
        },
    };

    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) };
    if snapshot == INVALID_HANDLE_VALUE {
        return false;
    }
    let mut entry = THREADENTRY32 {
        dwSize: std::mem::size_of::<THREADENTRY32>() as u32,
        ..THREADENTRY32::default()
    };
    let mut found = false;
    let mut next = unsafe { Thread32First(snapshot, &raw mut entry) } != 0;
    while next {
        if entry.th32OwnerProcessID == child.id() {
            let thread = unsafe { OpenThread(THREAD_SUSPEND_RESUME, 0, entry.th32ThreadID) };
            if !thread.is_null() {
                let previous_suspend_count = unsafe { ResumeThread(thread) };
                unsafe { CloseHandle(thread) };
                if previous_suspend_count == 1 {
                    found = true;
                    break;
                }
                if previous_suspend_count != 0 && previous_suspend_count != u32::MAX {
                    break;
                }
            }
        }
        next = unsafe { Thread32Next(snapshot, &raw mut entry) } != 0;
    }
    unsafe { CloseHandle(snapshot) };
    found
}

#[cfg(unix)]
fn capture_stream_async(
    mut stream: impl Read + std::os::fd::AsRawFd + Send + 'static,
    task_sink: Option<TaskOutputSink>,
) -> CaptureWorker {
    let (sender, receiver) = mpsc::sync_channel(1);
    let (cancel, cancelled) = mpsc::channel();
    std::thread::spawn(move || {
        let mut capture = StreamCapture {
            bytes: Vec::with_capacity(MAX_CAPTURE_BYTES_PER_STREAM),
            truncated: false,
            failed: false,
            timed_out: false,
            task_sink,
            task_output: None,
        };
        let mut buffer = [0_u8; 8192];
        loop {
            if cancelled.try_recv().is_ok() {
                capture.failed = true;
                capture.truncated = true;
                capture.timed_out = true;
                let _ = sender.send(finish_stream_capture(capture));
                return;
            }
            let mut descriptor = libc::pollfd {
                fd: stream.as_raw_fd(),
                events: libc::POLLIN | libc::POLLHUP,
                revents: 0,
            };
            let ready = unsafe { libc::poll(&raw mut descriptor, 1, 10) };
            if ready == 0 {
                continue;
            }
            if ready < 0 {
                if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                    continue;
                }
                capture.failed = true;
                let _ = sender.send(finish_stream_capture(capture));
                return;
            }
            if descriptor.revents & (libc::POLLERR | libc::POLLNVAL) != 0 {
                capture.failed = true;
                let _ = sender.send(finish_stream_capture(capture));
                return;
            }
            match stream.read(&mut buffer) {
                Ok(0) => {
                    let _ = sender.send(finish_stream_capture(capture));
                    return;
                }
                Ok(count) => {
                    if let Some(sink) = capture.task_sink.as_mut() {
                        sink.capture(&buffer[..count]);
                        if sink.failure.is_some() {
                            capture.failed = true;
                        }
                    }
                    let remaining =
                        MAX_CAPTURE_BYTES_PER_STREAM.saturating_sub(capture.bytes.len());
                    let retained = remaining.min(count);
                    capture.bytes.extend_from_slice(&buffer[..retained]);
                    if retained < count {
                        capture.truncated = true;
                    }
                }
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) => {
                    capture.failed = true;
                    let _ = sender.send(finish_stream_capture(capture));
                    return;
                }
            }
        }
    });
    CaptureWorker { receiver, cancel }
}

#[cfg(windows)]
fn capture_stream_async(
    mut stream: impl Read + std::os::windows::io::AsRawHandle + Send + 'static,
    task_sink: Option<TaskOutputSink>,
) -> CaptureWorker {
    use windows_sys::Win32::System::Pipes::PeekNamedPipe;

    let (sender, receiver) = mpsc::sync_channel(1);
    let (cancel, cancelled) = mpsc::channel();
    std::thread::spawn(move || {
        let mut capture = StreamCapture {
            bytes: Vec::with_capacity(MAX_CAPTURE_BYTES_PER_STREAM),
            truncated: false,
            failed: false,
            timed_out: false,
            task_sink,
            task_output: None,
        };
        let mut buffer = [0_u8; 8192];
        loop {
            if cancelled.try_recv().is_ok() {
                capture.failed = true;
                capture.truncated = true;
                capture.timed_out = true;
                let _ = sender.send(finish_stream_capture(capture));
                return;
            }
            let mut available = 0_u32;
            let peeked = unsafe {
                PeekNamedPipe(
                    stream.as_raw_handle().cast(),
                    std::ptr::null_mut(),
                    0,
                    std::ptr::null_mut(),
                    &raw mut available,
                    std::ptr::null_mut(),
                )
            };
            if peeked == 0 {
                let error = std::io::Error::last_os_error();
                if matches!(error.raw_os_error(), Some(109 | 232)) {
                    let _ = sender.send(finish_stream_capture(capture));
                } else {
                    capture.failed = true;
                    let _ = sender.send(finish_stream_capture(capture));
                }
                return;
            }
            if available == 0 {
                std::thread::sleep(Duration::from_millis(10));
                continue;
            }
            let read_len = buffer.len().min(available as usize);
            let count = match stream.read(&mut buffer[..read_len]) {
                Ok(0) => {
                    let _ = sender.send(finish_stream_capture(capture));
                    return;
                }
                Ok(count) => count,
                Err(_) => {
                    capture.failed = true;
                    let _ = sender.send(finish_stream_capture(capture));
                    return;
                }
            };
            if let Some(sink) = capture.task_sink.as_mut() {
                sink.capture(&buffer[..count]);
                if sink.failure.is_some() {
                    capture.failed = true;
                }
            }
            let remaining = MAX_CAPTURE_BYTES_PER_STREAM.saturating_sub(capture.bytes.len());
            let retained = remaining.min(count);
            capture.bytes.extend_from_slice(&buffer[..retained]);
            if retained < count {
                capture.truncated = true;
            }
        }
    });
    CaptureWorker { receiver, cancel }
}

fn receive_capture(worker: Option<CaptureWorker>) -> StreamCapture {
    let Some(worker) = worker else {
        return timed_out_capture();
    };
    match worker.receiver.recv_timeout(Duration::from_secs(2)) {
        Ok(capture) => capture,
        Err(_) => {
            let _ = worker.cancel.send(());
            worker
                .receiver
                .recv_timeout(Duration::from_millis(250))
                .unwrap_or_else(|_| timed_out_capture())
        }
    }
}

fn timed_out_capture() -> StreamCapture {
    StreamCapture {
        bytes: Vec::new(),
        truncated: true,
        failed: true,
        timed_out: true,
        task_sink: None,
        task_output: None,
    }
}

struct SchedulerState {
    ready: VecDeque<String>,
    commands: BTreeMap<String, VerificationCommand>,
    remaining_dependencies: BTreeMap<String, usize>,
    dependents: BTreeMap<String, Vec<String>>,
    blocked: BTreeSet<String>,
    completed: usize,
    total: usize,
    resource_budget: usize,
    reserved_resources: usize,
    cleanup_uncertain: bool,
    metrics: RuntimeMetrics,
}

impl SchedulerState {
    fn new(commands: Vec<VerificationCommand>, resource_budget: usize) -> Self {
        let executed_ids = commands
            .iter()
            .map(|command| command.id.clone())
            .collect::<BTreeSet<_>>();
        let mut by_id = BTreeMap::new();
        let mut remaining_dependencies = BTreeMap::new();
        let mut dependents: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for command in commands {
            let execution_dependencies = command
                .dependencies
                .iter()
                .filter(|dependency| executed_ids.contains(*dependency))
                .cloned()
                .collect::<Vec<_>>();
            remaining_dependencies.insert(command.id.clone(), execution_dependencies.len());
            for dependency in execution_dependencies {
                dependents
                    .entry(dependency)
                    .or_default()
                    .push(command.id.clone());
            }
            by_id.insert(command.id.clone(), command);
        }
        let ready = remaining_dependencies
            .iter()
            .filter_map(|(id, count)| (*count == 0).then_some(id.clone()))
            .collect::<VecDeque<_>>();
        let total = by_id.len();
        Self {
            ready,
            commands: by_id,
            remaining_dependencies,
            dependents,
            blocked: BTreeSet::new(),
            completed: 0,
            total,
            resource_budget,
            reserved_resources: 0,
            cleanup_uncertain: false,
            metrics: RuntimeMetrics::new(),
        }
    }

    fn take_ready(&mut self) -> Option<VerificationCommand> {
        if self.cleanup_uncertain {
            return None;
        }
        let position = self.ready.iter().position(|id| {
            self.commands.get(id).is_some_and(|command| {
                self.reserved_resources
                    .saturating_add(command.resource_weight)
                    <= self.resource_budget
            })
        })?;
        let id = self.ready.remove(position)?;
        let command = self.commands.remove(&id)?;
        self.reserved_resources = self
            .reserved_resources
            .saturating_add(command.resource_weight);
        self.metrics.active_processes = self.metrics.active_processes.saturating_add(1);
        self.metrics.max_concurrent_processes = self
            .metrics
            .max_concurrent_processes
            .max(self.metrics.active_processes);
        Some(command)
    }

    fn complete(
        &mut self,
        id: &str,
        protected: bool,
        resource_weight: usize,
        outcome: ExecutionOutcome,
    ) {
        self.completed += 1;
        self.reserved_resources = self.reserved_resources.saturating_sub(resource_weight);
        self.metrics.active_processes = self.metrics.active_processes.saturating_sub(1);
        self.metrics.nodes_executed += 1;
        if outcome.spawned {
            self.metrics.processes_spawned += 1;
        } else {
            self.metrics.process_spawn_failures += 1;
        }
        if protected && outcome.spawned {
            self.metrics.protected_nodes_executed += 1;
        }
        let cleanup_uncertain = outcome.cleanup_uncertain.is_some();
        if !outcome.passed {
            self.metrics.passed = false;
        }
        let passed = outcome.passed;
        self.metrics.outcomes.insert(id.into(), outcome);
        if cleanup_uncertain {
            self.cleanup_uncertain = true;
            let pending = self.commands.keys().cloned().collect::<Vec<_>>();
            self.completed = self.completed.saturating_add(pending.len());
            self.blocked.extend(pending);
            self.commands.clear();
            self.remaining_dependencies.clear();
            self.ready.clear();
            return;
        }
        if self.cleanup_uncertain {
            return;
        }
        let dependents = self.dependents.get(id).cloned().unwrap_or_default();
        if passed {
            for dependent in dependents {
                if self.blocked.contains(&dependent) {
                    continue;
                }
                let remaining = self
                    .remaining_dependencies
                    .get_mut(&dependent)
                    .expect("planned dependent exists");
                *remaining -= 1;
                if *remaining == 0 {
                    self.ready.push_back(dependent);
                }
            }
        } else {
            for dependent in dependents {
                self.block(dependent);
            }
        }
    }

    fn block(&mut self, id: String) {
        if !self.blocked.insert(id.clone()) {
            return;
        }
        self.ready.retain(|ready_id| ready_id != &id);
        self.commands.remove(&id);
        self.remaining_dependencies.remove(&id);
        self.completed += 1;
        let dependents = self.dependents.get(&id).cloned().unwrap_or_default();
        for dependent in dependents {
            self.block(dependent);
        }
    }
}

#[derive(Clone)]
struct RuntimeMetrics {
    active_processes: usize,
    max_concurrent_processes: usize,
    nodes_executed: usize,
    processes_spawned: usize,
    process_spawn_failures: usize,
    protected_nodes_executed: usize,
    passed: bool,
    outcomes: BTreeMap<String, ExecutionOutcome>,
}

impl RuntimeMetrics {
    fn new() -> Self {
        Self {
            active_processes: 0,
            max_concurrent_processes: 0,
            nodes_executed: 0,
            processes_spawned: 0,
            process_spawn_failures: 0,
            protected_nodes_executed: 0,
            passed: true,
            outcomes: BTreeMap::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retired_native_invocation_wire_is_an_unknown_variant() {
        let wire = serde_json::json!({
            "portable_native_invocation": {"publicationDigest": digest('a')}
        });
        let error = serde_json::from_value::<PlannedSatisfaction>(wire)
            .expect_err("retired native invocation must not remain a supported wire variant");
        assert_eq!(error.classify(), serde_json::error::Category::Data);
        assert!(
            error
                .to_string()
                .contains("unknown variant `portable_native_invocation`")
        );
    }

    #[test]
    fn retired_source_observation_wire_is_an_unknown_variant() {
        let wire = serde_json::json!({
            "portable_source_observation": {"admissionRef": "historical", "sourceRoot": digest('b')}
        });
        let error = serde_json::from_value::<PlannedSatisfaction>(wire)
            .expect_err("retired source observation must not remain a supported wire variant");
        assert_eq!(error.classify(), serde_json::error::Category::Data);
        assert!(
            error
                .to_string()
                .contains("unknown variant `portable_source_observation`")
        );
    }

    #[test]
    fn ordinary_execution_and_receipt_reuse_wire_roundtrip() {
        for (state, wire) in [
            (PlannedSatisfaction::Execution, "execution"),
            (PlannedSatisfaction::ReusedReceipt, "reused_receipt"),
        ] {
            let encoded = serde_json::to_value(&state).unwrap();
            assert_eq!(encoded, serde_json::json!(wire));
            assert_eq!(
                serde_json::from_value::<PlannedSatisfaction>(encoded).unwrap(),
                state
            );
        }
    }

    fn digest(byte: char) -> String {
        format!("sha256:{}", byte.to_string().repeat(64))
    }

    fn context(command_digest: String) -> EvidenceContext {
        EvidenceContext {
            content_digest: digest('a'),
            diff: cockpit_evidence::DiffIdentity {
                base_commit: "a".repeat(40),
                head_commit: "b".repeat(40),
                changed_paths_digest: digest('c'),
            },
            environment_digest: digest('d'),
            command_digest,
            scope_digest: digest('e'),
            governance_digest: digest('f'),
            toolchain_digest: digest('1'),
            policy_digest: digest('2'),
            profile_digest: digest('3'),
            stage: "task".into(),
            runner: "local".into(),
        }
    }

    #[test]
    fn process_start_gate_rejection_does_not_spawn_the_child() {
        let marker = std::env::temp_dir().join(format!(
            "ai-cockpit-process-start-gate-{}-{}.marker",
            std::process::id(),
            unix_epoch_millis()
        ));
        let _ = std::fs::remove_file(&marker);
        let command = VerificationCommand::new(
            "late-admission",
            "sh",
            vec![
                "-c".into(),
                "printf started > \"$1\"".into(),
                "sh".into(),
                marker.to_string_lossy().into_owned(),
            ],
            VerificationReusePolicy::NeverReuse,
        );
        let gate: ProcessStartGate =
            Arc::new(|_node_id, _spawn| Err("admission changed before spawn".into()));

        let receipt = execute_bounded_with_process_observer_and_start_gate(
            vec![command],
            1,
            |_node_id, _process_group_id, _active| Ok(()),
            gate,
        )
        .expect("a rejected process start remains a durable failed receipt");

        assert_eq!(receipt.processes_spawned, 0);
        assert!(
            !marker.exists(),
            "rejected command must not create its marker"
        );
        assert!(
            !receipt.execution_records[0].spawned,
            "the receipt must preserve that no child was started"
        );
        assert!(!receipt.results[0].passed);
    }

    #[test]
    fn plan_reports_the_bound_fields_that_make_cached_evidence_stale() {
        let now = 1_000;
        let command = VerificationCommand::new(
            "node",
            "true",
            Vec::new(),
            VerificationReusePolicy::Reusable,
        );
        let receipt_context = context(command.command_digest());
        let receipt =
            ReusableReceipt::new("node", true, receipt_context, &digest('4'), now, now + 60)
                .expect("valid reusable receipt");
        let mut current_context = context(command.command_digest());
        current_context.environment_digest = digest('5');
        let command = command.with_reuse_candidate(Some(receipt), current_context);

        let plan = plan_verification_commands(vec![command], now).expect("plan");
        let planned = plan.commands().first().expect("planned node");

        assert_eq!(planned.action, PlannedAction::Execute);
        assert_eq!(planned.state, PlannedState::Stale);
        assert_eq!(
            planned.reason,
            PlannedReason::Evidence(ReuseReason::BindingMismatch)
        );
        assert_eq!(planned.binding_mismatches, vec!["environmentDigest"]);
    }

    #[test]
    fn failed_dependency_is_not_made_ready() {
        let upstream = VerificationCommand::new(
            "a-upstream",
            "false",
            Vec::new(),
            VerificationReusePolicy::NeverReuse,
        );
        let dependent = VerificationCommand::new(
            "b-dependent",
            "true",
            Vec::new(),
            VerificationReusePolicy::NeverReuse,
        )
        .with_dependencies(vec!["a-upstream".into()]);
        let independent = VerificationCommand::new(
            "c-independent",
            "true",
            Vec::new(),
            VerificationReusePolicy::NeverReuse,
        );
        let mut state = SchedulerState::new(vec![upstream, dependent, independent], 3);

        let command = state.take_ready().expect("upstream starts first");
        assert_eq!(command.id, "a-upstream");
        state.complete(
            &command.id,
            false,
            command.resource_weight,
            ExecutionOutcome {
                spawned: true,
                passed: false,
                exit_code: None,
                termination_signal: None,
                stdout: Vec::new(),
                stderr: Vec::new(),
                stdout_truncated: false,
                stderr_truncated: false,
                output_digest: None,
                output_truncated: false,
                timed_out: false,
                elapsed_ms: 0,
                timeout_seconds: command.timeout_seconds,
                deadline_ms: 0,
                cleanup_uncertain: None,
                task_output_capture: None,
            },
        );

        let next = state
            .take_ready()
            .expect("independent node remains runnable");
        assert_eq!(next.id, "c-independent");
        assert!(
            state.take_ready().is_none(),
            "failed dependency must not make its dependent ready"
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn proc_stat_scan_classifies_only_a_disappearing_read() {
        struct ReadError(i32);

        impl Read for ReadError {
            fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
                Err(std::io::Error::from_raw_os_error(self.0))
            }
        }

        for errno in [libc::EACCES, libc::EIO, libc::ENOENT, libc::EAGAIN] {
            for observation in [
                ProcStatObservation::Scan,
                ProcStatObservation::ConfirmIdentity,
            ] {
                assert_eq!(
                    observation
                        .read(ReadError(errno))
                        .unwrap_err()
                        .raw_os_error(),
                    Some(errno)
                );
            }
        }
        assert_eq!(
            ProcStatObservation::ConfirmIdentity
                .read(ReadError(libc::ESRCH))
                .unwrap_err()
                .raw_os_error(),
            Some(libc::ESRCH)
        );
        assert_eq!(
            ProcStatObservation::Scan
                .read(ReadError(libc::ESRCH))
                .unwrap(),
            None
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn proc_stat_scan_recognizes_a_normally_exited_child() {
        use std::process::{Command, Stdio};

        let mut child = Command::new("cat").stdin(Stdio::piped()).spawn().unwrap();
        let path = format!("/proc/{}/stat", child.id());
        let scan = std::fs::File::open(&path).unwrap();
        let confirm = std::fs::File::open(&path).unwrap();
        drop(child.stdin.take());
        assert!(child.wait().unwrap().success());
        assert_eq!(
            ProcStatObservation::ConfirmIdentity
                .read(confirm)
                .unwrap_err()
                .raw_os_error(),
            Some(libc::ESRCH)
        );
        assert_eq!(ProcStatObservation::Scan.read(scan).unwrap(), None);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn proc_fallback_bounds_live_scan_without_treating_disappearance_as_empty() {
        let started = Instant::now();
        let mut budget = VerificationProcScanBudget::default();
        let result = observe_verification_supervisor_children(
            std::process::id(),
            started + Duration::from_secs(9),
            &mut budget,
        );
        let elapsed_ms = started.elapsed().as_millis();
        assert!(budget.entries_scanned > 0);
        assert!(elapsed_ms < 9_000, "bounded scan took {elapsed_ms}ms");
        match result {
            Ok(snapshot) => {
                assert!(budget.stat_bytes_read > 0);
                eprintln!(
                    "verification_proc_scan_entries={} stat_bytes={} direct_children={} elapsed_ms={elapsed_ms}",
                    budget.entries_scanned,
                    budget.stat_bytes_read,
                    snapshot.children.len(),
                );
            }
            Err(error) => {
                assert_eq!(error.phase, "proc_entry_race");
                assert!(error.retryable);
                eprintln!(
                    "verification_proc_scan_entries={} stat_bytes={} outcome=retryable_proc_entry_race elapsed_ms={elapsed_ms}",
                    budget.entries_scanned, budget.stat_bytes_read,
                );
            }
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn verifier_command_supervisor_reaps_detached_descendant() {
        let executable = std::env::current_exe().expect("resolve test executable");
        let supervisor = VerificationSupervisorLaunch::test_harness(
            executable,
            vec![
                "--exact".into(),
                "tests::verifier_supervisor_worker_entry".into(),
                "--nocapture".into(),
            ],
        );
        let command = VerificationCommand::new(
            "detached-descendant-probe",
            "sh",
            vec![
                "-c".into(),
                "setsid /bin/sleep 30 >/dev/null 2>&1 & echo $!".into(),
            ],
            VerificationReusePolicy::NeverReuse,
        )
        .with_timeout_seconds(2);
        let gate: ProcessStartGate = Arc::new(|_, spawn| spawn());
        let receipt = execute_bounded_with_process_observer_and_start_gate_supervised(
            vec![command],
            1,
            |_node_id, _process_id, _started| Ok(()),
            gate,
            supervisor,
        )
        .expect("execute detached-descendant probe under supervisor");
        assert!(receipt.passed, "supervised probe failed: {receipt:?}");
        let stdout = decode_hex_bytes(&receipt.execution_records[0].stdout_hex)
            .expect("decode supervised child stdout");
        let child_pid = String::from_utf8_lossy(&stdout)
            .trim()
            .parse::<libc::pid_t>()
            .expect("read detached child PID");
        eprintln!("supervisor_detached_descendant_pid={child_pid}");
        assert!(
            !std::path::PathBuf::from(format!("/proc/{child_pid}/stat")).exists(),
            "verification must reap a descendant that detached into another process group"
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn workspace_coverage_supervisor_timeout_cleans_owned_descendants_preserves_foreign_group_and_recovers()
     {
        use std::os::unix::process::CommandExt;

        struct ChildCleanup(Child);
        impl Drop for ChildCleanup {
            fn drop(&mut self) {
                if self.0.try_wait().ok().flatten().is_none() {
                    let _ = self.0.kill();
                    let _ = self.0.wait();
                }
            }
        }

        let mut unrelated = ChildCleanup(
            Command::new("/bin/sleep")
                .arg("30")
                .process_group(0)
                .spawn()
                .expect("spawn an unrelated process in its own group"),
        );
        let started = Instant::now();
        let (timed_out, command_pid) = run_direct_supervisor_probe(
            "workspace-coverage-timeout-owned-descendants",
            "/bin/sh",
            vec![
                "-c".into(),
                "setsid /bin/sleep 30 >/dev/null 2>&1 & echo $!; wait".into(),
            ],
            1,
        );
        assert!(started.elapsed() < Duration::from_secs(8));
        assert!(
            !timed_out.passed,
            "timed-out work cannot pass: {timed_out:?}"
        );
        assert_eq!(timed_out.execution_records.len(), 1);
        assert!(timed_out.execution_records[0].timed_out);
        assert_eq!(timed_out.execution_records[0].exit_code, None);
        assert!(timed_out.execution_records[0].cleanup_uncertainty.is_none());
        assert_ne!(command_pid, 0);

        let descendant = decode_hex_bytes(&timed_out.execution_records[0].stdout_hex)
            .expect("decode detached descendant PID");
        let descendant: libc::pid_t = String::from_utf8_lossy(&descendant)
            .trim()
            .parse()
            .expect("parse detached descendant PID");
        assert!(descendant > 0 && descendant as u32 != command_pid);
        assert!(
            !std::path::PathBuf::from(format!("/proc/{descendant}/stat")).exists(),
            "timeout cleanup must reap its detached descendant"
        );
        assert!(
            unrelated
                .0
                .try_wait()
                .expect("observe unrelated group")
                .is_none(),
            "cleanup must leave an unrelated process group running"
        );
        unrelated.0.kill().expect("stop unrelated fixture");
        unrelated.0.wait().expect("reap unrelated fixture");

        let (after_cleanup, next_pid) = run_direct_supervisor_probe(
            "workspace-coverage-after-timeout",
            "/usr/bin/true",
            vec![],
            5,
        );
        assert!(
            after_cleanup.passed,
            "the supervisor must remain usable after cleanup: {after_cleanup:?}"
        );
        assert_eq!(after_cleanup.execution_records[0].exit_code, Some(0));
        assert_ne!(next_pid, 0);
        assert!(
            !std::path::PathBuf::from(format!("/proc/{next_pid}/stat")).exists(),
            "successful work must leave no direct child behind"
        );
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn run_direct_supervisor_probe(
        node_id: &str,
        program: &str,
        args: Vec<String>,
        timeout_seconds: u64,
    ) -> (VerificationReceipt, u32) {
        let executable = std::env::current_exe().expect("resolve test executable");
        let supervisor = VerificationSupervisorLaunch::test_harness(
            executable,
            vec![
                "--exact".into(),
                "tests::verifier_supervisor_worker_entry".into(),
                "--nocapture".into(),
            ],
        );
        run_direct_supervisor_probe_with_launch(node_id, program, args, timeout_seconds, supervisor)
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn run_direct_supervisor_probe_with_launch(
        node_id: &str,
        program: &str,
        args: Vec<String>,
        timeout_seconds: u64,
        supervisor: VerificationSupervisorLaunch,
    ) -> (VerificationReceipt, u32) {
        use std::sync::atomic::{AtomicU32, Ordering};

        let command =
            VerificationCommand::new(node_id, program, args, VerificationReusePolicy::NeverReuse)
                .with_timeout_seconds(timeout_seconds);
        let child_pid = Arc::new(AtomicU32::new(0));
        let observed_pid = Arc::clone(&child_pid);
        let gate: ProcessStartGate = Arc::new(|_, spawn| spawn());
        let receipt = execute_bounded_with_process_observer_and_start_gate_supervised(
            vec![command],
            1,
            move |_node_id, process_id, started| {
                if started {
                    observed_pid.store(process_id, Ordering::Release);
                }
                Ok(())
            },
            gate,
            supervisor,
        )
        .expect("execute direct-child probe under supervisor");
        (receipt, child_pid.load(Ordering::Acquire))
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn mac_supervisor_accepts_reaped_managed_child_without_claiming_descendant_cleanup() {
        let (receipt, child_pid) =
            run_direct_supervisor_probe("mac-direct-exit", "/usr/bin/true", vec![], 5);
        assert_ne!(child_pid, 0);
        assert!(receipt.passed);
        assert!(receipt.receipt_candidates.is_empty());
        let record = &receipt.execution_records[0];
        assert_eq!(record.exit_code, Some(0));
        assert_eq!(
            record.command_result,
            Some(ObservedCommandResult::Succeeded)
        );
        assert!(record.cleanup_uncertainty.is_none());
        assert!(record.unmanaged_descendants_unproved);
        assert!(!record.timed_out);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn mac_supervisor_timeout_is_uncertain_and_does_not_signal_unrelated_child() {
        let mut unrelated = Command::new("/bin/sleep")
            .arg("5")
            .spawn()
            .expect("spawn exact test-owned unrelated child");
        let (receipt, child_pid) =
            run_direct_supervisor_probe("mac-timeout", "/bin/sleep", vec!["30".into()], 1);
        let unrelated_status = unrelated.try_wait().expect("observe exact unrelated child");
        let _ = unrelated.kill();
        let _ = unrelated.wait();
        assert!(unrelated_status.is_none(), "unrelated child must survive");
        assert_ne!(child_pid, 0);
        assert!(!receipt.passed);
        assert!(receipt.receipt_candidates.is_empty());
        let record = &receipt.execution_records[0];
        assert!(record.timed_out);
        assert_eq!(record.exit_code, None);
        assert_eq!(record.command_result, Some(ObservedCommandResult::Unknown));
        assert!(record.unmanaged_descendants_unproved);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn mac_timeout_bounds_an_original_group_member_without_claiming_all_descendants() {
        let marker = std::env::temp_dir().join(format!(
            "ai-cockpit-mac-original-group-{}-{}.started",
            std::process::id(),
            unix_epoch_millis()
        ));
        let survived = marker.with_extension("survived");
        let _ = std::fs::remove_file(&marker);
        let _ = std::fs::remove_file(&survived);
        let child_script = r#"import os,pathlib,sys,time
marker=pathlib.Path(sys.argv[1])
marker.write_text(str(os.getpgrp()))
time.sleep(4)
marker.with_suffix('.survived').write_text('survived')
"#;
        let parent_script = r#"import pathlib,subprocess,sys,time
marker=pathlib.Path(sys.argv[1])
subprocess.Popen([sys.executable,'-c',sys.argv[2],str(marker)],stdin=subprocess.DEVNULL,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL,close_fds=True)
deadline=time.monotonic()+1
while not marker.exists() and time.monotonic()<deadline:
    time.sleep(.01)
time.sleep(30)
"#;
        let (receipt, leader_pid) = run_direct_supervisor_probe(
            "mac-original-group-timeout",
            "python3",
            vec![
                "-c".into(),
                parent_script.into(),
                marker.to_string_lossy().into_owned(),
                child_script.into(),
            ],
            2,
        );
        assert!(marker.exists(), "the same-group member must start");
        assert_eq!(
            std::fs::read_to_string(&marker)
                .expect("same-group member marker")
                .parse::<u32>()
                .expect("member process-group ID"),
            leader_pid,
            "the member must remain in the verifier's original group"
        );
        let record = &receipt.execution_records[0];
        assert!(record.timed_out);
        assert!(!receipt.passed);
        assert!(receipt.receipt_candidates.is_empty());
        let stderr = decode_hex_bytes(&record.stderr_hex).expect("decode bounded diagnostic");
        assert!(
            String::from_utf8_lossy(&stderr)
                .contains("mac_original_group_signal: attempted=true return="),
            "the actual original-group syscall return must be retained"
        );
        std::thread::sleep(Duration::from_secs(5));
        assert!(!survived.exists(), "original-group member survived timeout");
        let _ = std::fs::remove_file(marker);
        let _ = std::fs::remove_file(survived);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn mac_supervisor_does_not_claim_an_unregistered_escaped_descendant() {
        let script = "import subprocess,sys; subprocess.Popen([sys.executable,'-c','import time; time.sleep(1)'], start_new_session=True, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, close_fds=True)";
        let (receipt, _) = run_direct_supervisor_probe(
            "mac-escaped-descendant",
            "python3",
            vec!["-c".into(), script.into()],
            5,
        );
        assert!(receipt.passed);
        assert!(receipt.receipt_candidates.is_empty());
        assert_eq!(receipt.execution_records[0].exit_code, Some(0));
        assert_eq!(
            receipt.execution_records[0].command_result,
            Some(ObservedCommandResult::Succeeded)
        );
        assert!(receipt.execution_records[0].cleanup_uncertainty.is_none());
        assert!(receipt.execution_records[0].unmanaged_descendants_unproved);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn mac_double_fork_closed_pipes_and_changed_cwd_remain_outside_managed_scope() {
        let directory = std::env::temp_dir().join(format!(
            "ai-cockpit-mac-double-fork-{}-{}",
            std::process::id(),
            unix_epoch_millis()
        ));
        std::fs::create_dir(&directory).expect("create isolated fixture directory");
        let marker = directory.join("grandchild-cwd");
        let script = r#"import os,pathlib,sys,time
marker=pathlib.Path(sys.argv[1])
target=sys.argv[2]
first=os.fork()
if first==0:
    os.setsid()
    second=os.fork()
    if second==0:
        os.chdir(target)
        null=os.open(os.devnull,os.O_RDWR)
        for fd in (0,1,2):
            os.dup2(null,fd)
        if null>2:
            os.close(null)
        os.closerange(3,256)
        marker.write_text(os.getcwd())
        time.sleep(2)
        os._exit(0)
    os._exit(0)
os.waitpid(first,0)
deadline=time.monotonic()+1
while not marker.exists() and time.monotonic()<deadline:
    time.sleep(.01)
"#;
        let (receipt, _) = run_direct_supervisor_probe(
            "mac-double-fork-chdir",
            "python3",
            vec![
                "-c".into(),
                script.into(),
                marker.to_string_lossy().into_owned(),
                directory.to_string_lossy().into_owned(),
            ],
            5,
        );
        assert_eq!(
            std::fs::read_to_string(&marker).expect("escaped grandchild marker"),
            std::fs::canonicalize(&directory)
                .expect("canonical fixture directory")
                .to_string_lossy()
        );
        assert!(receipt.passed);
        assert!(receipt.receipt_candidates.is_empty());
        let record = &receipt.execution_records[0];
        assert_eq!(record.exit_code, Some(0));
        assert_eq!(
            record.command_result,
            Some(ObservedCommandResult::Succeeded)
        );
        assert!(record.cleanup_uncertainty.is_none());
        assert!(record.unmanaged_descendants_unproved);
        std::thread::sleep(Duration::from_secs(3));
        std::fs::remove_dir_all(directory).expect("remove fixture files");
    }

    #[cfg(target_os = "macos")]
    fn wait_mac_test_worker(child: &mut Child) -> std::process::ExitStatus {
        let deadline = Instant::now() + Duration::from_secs(6);
        loop {
            match child.try_wait() {
                Ok(Some(status)) => return status,
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                Ok(None) | Err(_) => {
                    let _ = child.kill();
                    let _ = mac_reap_owned_child_bounded_with(
                        child,
                        Duration::from_secs(1),
                        Child::try_wait,
                    );
                    panic!("isolated supervisor did not exit within its test watchdog");
                }
            }
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn mac_parent_disconnect_keeps_command_unpassed_after_owned_child_cancellation() {
        use std::os::unix::process::CommandExt;

        let command = VerificationCommand::new(
            "mac-parent-disconnect",
            "/bin/sleep",
            vec!["3".into()],
            VerificationReusePolicy::NeverReuse,
        )
        .with_timeout_seconds(5);
        let request = VerificationSupervisorRequest::from_command(&command, None, None);
        let mut request_bytes = serde_json::to_vec(&request).expect("encode supervisor request");
        request_bytes.push(b'\n');
        let executable = std::env::current_exe().expect("resolve test executable");
        let mut worker = Command::new(executable)
            .args([
                "--exact",
                "tests::verifier_supervisor_worker_entry",
                "--nocapture",
                "--test-threads=1",
            ])
            .env("AI_COCKPIT_VERIFICATION_SUPERVISOR_TEST", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .process_group(0)
            .spawn()
            .expect("spawn test-owned supervisor");
        let mut stdin = worker.stdin.take().expect("supervisor stdin");
        stdin
            .write_all(&request_bytes)
            .and_then(|()| stdin.flush())
            .expect("send verifier request");
        let stderr = worker.stderr.take().expect("supervisor stderr");
        let (sender, receiver) = mpsc::sync_channel(4);
        let reader = std::thread::spawn(move || read_supervisor_messages(stderr, sender));
        let started = receiver.recv_timeout(SUPERVISOR_STARTUP_DEADLINE);
        drop(stdin);
        let response = receiver.recv_timeout(SUPERVISOR_PARENT_CLEANUP_GRACE);
        let status = wait_mac_test_worker(&mut worker);
        reader.join().expect("join bounded message reader");
        assert!(matches!(
            started,
            Ok(Ok(VerificationSupervisorMessage::Started {
                process_id: Some(_),
                error: None
            }))
        ));
        let Ok(Ok(VerificationSupervisorMessage::Outcome { outcome })) = response else {
            panic!("parent disconnect must yield a bounded outcome: {response:?}");
        };
        let outcome = ExecutionOutcome::try_from(*outcome).expect("decode bounded outcome");
        assert!(status.success());
        assert!(!outcome.passed);
        assert_eq!(outcome.exit_code, None);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn mac_supervisor_owner_death_keeps_command_and_cleanup_unknown() {
        let executable = std::env::current_exe().expect("resolve test executable");
        let supervisor = VerificationSupervisorLaunch::test_harness(
            executable,
            vec![
                "--exact".into(),
                "tests::verifier_supervisor_worker_entry".into(),
                "--nocapture".into(),
            ],
        )
        .with_test_environment(
            "AI_COCKPIT_VERIFICATION_SUPERVISOR_TEST_EXIT_AFTER_STARTED",
            "1",
        );
        let (receipt, child_pid) = run_direct_supervisor_probe_with_launch(
            "mac-owner-death",
            "/bin/sleep",
            vec!["2".into()],
            5,
            supervisor,
        );
        assert_ne!(child_pid, 0, "missing observed PID; receipt: {receipt:?}");
        assert!(!receipt.passed);
        assert!(receipt.receipt_candidates.is_empty());
        let record = &receipt.execution_records[0];
        assert_eq!(record.exit_code, None);
        assert_eq!(record.command_result, Some(ObservedCommandResult::Unknown));
        assert!(record.cleanup_uncertainty.is_some());
        std::thread::sleep(Duration::from_secs(3));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn mac_supervisor_output_saturation_preserves_uncertainty() {
        let (receipt, _) = run_direct_supervisor_probe(
            "mac-output-cap",
            "python3",
            vec![
                "-c".into(),
                "import sys; sys.stdout.buffer.write(b'x' * 2000000); sys.stdout.flush()".into(),
            ],
            5,
        );
        assert!(!receipt.passed);
        assert!(receipt.receipt_candidates.is_empty());
        let record = &receipt.execution_records[0];
        assert!(record.stdout_truncated);
        let stderr = decode_hex_bytes(&record.stderr_hex).expect("decode bounded diagnostic");
        assert!(!String::from_utf8_lossy(&stderr).contains("mac_descendant_boundary"));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn mac_owned_child_birth_read_diagnostic() {
        use std::os::unix::process::CommandExt;

        let mut running = Command::new("/bin/sleep")
            .arg("2")
            .process_group(0)
            .spawn()
            .expect("spawn live test-owned child");
        let live_identity = mac_process_identity(running.id());
        eprintln!("live owned child identity: {live_identity:?}");
        let _ = running.kill();
        let _ = running.wait();

        let mut exited = Command::new("/usr/bin/true")
            .process_group(0)
            .spawn()
            .expect("spawn exiting test-owned child");
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            if supervisor_pipe::observe_owned_child_exit(&exited)
                .expect("observe exact test-owned child")
            {
                break;
            }
            assert!(Instant::now() < deadline, "child did not exit in time");
            std::thread::sleep(Duration::from_millis(10));
        }
        let zombie_identity = mac_process_identity(exited.id());
        eprintln!("unreaped exited child identity: {zombie_identity:?}");
        exited.wait().expect("reap exact test-owned child");
        assert!(
            live_identity.is_ok(),
            "running owned child identity must be readable"
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn mac_same_numeric_pid_changed_birth_never_reaches_signal_sink() {
        let original = MacOwnedChildIdentity {
            pid: 42,
            started_seconds: 100,
            started_microseconds: 1,
        };
        let changed = MacOwnedChildIdentity {
            started_microseconds: 2,
            ..original
        };
        MAC_SPAWN_IDENTITIES.with(|recorded| {
            recorded.borrow_mut().insert(original.pid, Some(original));
        });
        let mut observations = [original, changed].into_iter();
        let mut signals = Vec::new();
        let authorized = mac_signal_registered_group_with(
            original.pid,
            || Ok(observations.next().expect("two observations")),
            |pid| {
                signals.push(pid);
                (0, None)
            },
        );
        assert!(
            !authorized.attempted(),
            "identity change at the final check must refuse the signal"
        );
        assert!(signals.is_empty(), "no numeric PID reaches the signal sink");

        let mut signals = Vec::new();
        let authorized = mac_signal_registered_group_with(
            original.pid,
            || Ok(changed),
            |pid| {
                signals.push(pid);
                (0, None)
            },
        );
        assert!(
            !authorized.attempted(),
            "a changed birth before the first check also refuses the signal"
        );
        assert!(signals.is_empty());

        let mut signals = Vec::new();
        let authorized = mac_signal_registered_group_with(
            original.pid,
            || Ok(original),
            |pid| {
                signals.push(pid);
                (0, None)
            },
        );
        assert!(
            authorized.attempted(),
            "the recorded sink must be reachable for a matching identity"
        );
        assert_eq!(signals, [original.pid]);
        MAC_SPAWN_IDENTITIES.with(|recorded| {
            recorded.borrow_mut().remove(&original.pid);
        });
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn mac_failed_original_group_signal_records_return_and_reaps_direct_child() {
        use std::os::unix::process::CommandExt;

        let mut owned = Command::new("/bin/sleep")
            .arg("5")
            .process_group(0)
            .spawn()
            .expect("spawn exact owned child");
        mac_register_spawned_child(&owned);
        let mut unrelated = Command::new("/bin/sleep")
            .arg("5")
            .process_group(0)
            .spawn()
            .expect("spawn separate unrelated child");
        let owned_id = owned.id();
        let mut signal_calls = Vec::new();
        let mut diagnostic = None;
        let attempted =
            mac_terminate_owned_tree_with(&mut owned, owned_id, &mut diagnostic, |pid| {
                signal_calls.push(pid);
                (-1, Some(libc::EPERM))
            });
        let direct_status = owned.wait().expect("reap exact owned child");
        let unrelated_alive = unrelated
            .try_wait()
            .expect("observe exact unrelated child")
            .is_none();
        let _ = unrelated.kill();
        let _ = unrelated.wait();

        assert!(attempted, "the exact child remains safe to reap");
        assert_eq!(signal_calls, [owned_id]);
        assert!(
            diagnostic
                .as_deref()
                .is_some_and(|value| value.contains("attempted=true return=-1")),
            "the failed syscall return must be recorded"
        );
        assert!(!direct_status.success());
        assert!(unrelated_alive, "unrelated child must survive");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn mac_failed_group_and_direct_kill_return_after_bounded_observation() {
        use std::os::unix::process::CommandExt;

        let mut owned = Command::new("/bin/sleep")
            .arg("5")
            .process_group(0)
            .spawn()
            .expect("spawn exact owned child");
        mac_register_spawned_child(&owned);
        let mut unrelated = Command::new("/bin/sleep")
            .arg("5")
            .process_group(0)
            .spawn()
            .expect("spawn separate unrelated child");
        let owned_id = owned.id();
        let mut group_calls = Vec::new();
        let mut direct_calls = 0;
        let mut diagnostic = None;
        let attempted = mac_terminate_owned_tree_with_operations(
            &mut owned,
            owned_id,
            &mut diagnostic,
            |pid| {
                group_calls.push(pid);
                (-1, Some(libc::EPERM))
            },
            |_child| {
                direct_calls += 1;
                Err(std::io::Error::from_raw_os_error(libc::EPERM))
            },
        );
        let started = Instant::now();
        let reaped = mac_reap_owned_child_bounded_with(
            &mut owned,
            Duration::from_millis(50),
            Child::try_wait,
        )
        .expect("observe exact child without a signal");
        let observation_elapsed = started.elapsed();
        let owned_alive = owned.try_wait().expect("owned child observation").is_none();
        let unrelated_alive = unrelated
            .try_wait()
            .expect("unrelated child observation")
            .is_none();
        let _ = owned.kill();
        let _ = owned.wait();
        let _ = unrelated.kill();
        let _ = unrelated.wait();

        assert!(attempted);
        assert_eq!(group_calls, [owned_id]);
        assert_eq!(direct_calls, 1);
        assert!(
            diagnostic.as_deref().is_some_and(|value| {
                value.contains("return=-1")
                    && value.contains("direct_child_kill: attempted=true result=error")
                    && value.contains("errno=Some(1)")
            }),
            "both failed termination results must remain visible"
        );
        assert!(reaped.is_none(), "an attempted signal is not an exit");
        assert!(observation_elapsed < Duration::from_secs(1));
        assert!(owned_alive, "the fixture retains its live Child handle");
        assert!(unrelated_alive, "no unrelated process was signalled");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn mac_direct_reap_observation_error_preserves_owned_handle() {
        use std::os::unix::process::CommandExt;

        let mut owned = Command::new("/bin/sleep")
            .arg("5")
            .process_group(0)
            .spawn()
            .expect("spawn exact owned child");
        let result =
            mac_reap_owned_child_bounded_with(&mut owned, Duration::from_millis(50), |_child| {
                Err(std::io::Error::from_raw_os_error(libc::ECHILD))
            });
        let alive = owned.try_wait().expect("owned child observation").is_none();
        let _ = owned.kill();
        let _ = owned.wait();

        assert_eq!(result.unwrap_err().raw_os_error(), Some(libc::ECHILD));
        assert!(alive, "an observation failure does not prove exit");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn mac_direct_reap_pending_observation_expires_without_losing_ownership() {
        let mut owned = Command::new("/bin/sleep")
            .arg("5")
            .spawn()
            .expect("spawn exact owned child");
        let mut unrelated = Command::new("/bin/sleep")
            .arg("5")
            .spawn()
            .expect("spawn unrelated child");
        let started = Instant::now();
        let result =
            mac_reap_owned_child_bounded_with(&mut owned, Duration::from_millis(50), |_child| {
                Ok(None)
            })
            .expect("pending observation is bounded");
        let elapsed = started.elapsed();
        let owned_alive = owned.try_wait().expect("owned observation").is_none();
        let unrelated_alive = unrelated
            .try_wait()
            .expect("unrelated observation")
            .is_none();
        let _ = owned.kill();
        let _ = owned.wait();
        let _ = unrelated.kill();
        let _ = unrelated.wait();

        assert!(result.is_none(), "pending wait cannot prove direct reaping");
        assert!(elapsed < Duration::from_secs(1), "wait took {elapsed:?}");
        assert!(owned_alive, "the fixture still owns its live Child handle");
        assert!(unrelated_alive, "the unrelated process must survive");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn mac_echild_observation_never_signals_owned_or_unrelated_child() {
        use std::os::unix::process::CommandExt;

        fn ownership_lost(_: &mut Child) -> std::io::Result<bool> {
            Err(std::io::Error::from_raw_os_error(libc::ECHILD))
        }

        let mut owned = Command::new("/bin/sleep")
            .arg("5")
            .process_group(0)
            .spawn()
            .expect("spawn exact owned child");
        mac_register_spawned_child(&owned);
        let mut unrelated = Command::new("/bin/sleep")
            .arg("5")
            .process_group(0)
            .spawn()
            .expect("spawn separate unrelated child");

        let owned_id = owned.id();
        let identity_registered = mac_expected_child_identity(owned_id).is_ok();
        let mut signals = Vec::new();
        let mut identity_observations = 0;
        let signal_authorized = mac_signal_registered_group_with(
            owned_id,
            || {
                identity_observations += 1;
                Err(std::io::Error::from_raw_os_error(libc::ECHILD))
            },
            |pid| {
                signals.push(pid);
                (0, None)
            },
        );
        let mut forced = false;
        let cleanup_result = wait_supervisor_cleanup_with_operations(
            &mut owned,
            owned_id,
            Duration::from_millis(80),
            &mut forced,
            None,
            ownership_lost,
            Child::try_wait,
        );
        let owned_alive = owned
            .try_wait()
            .expect("observe exact owned child")
            .is_none();
        let unrelated_alive = unrelated
            .try_wait()
            .expect("observe exact unrelated child")
            .is_none();
        let _ = owned.kill();
        let _ = owned.wait();
        let _ = unrelated.kill();
        let _ = unrelated.wait();

        assert!(identity_registered, "live owned identity must be recorded");
        assert_eq!(
            identity_observations, 1,
            "the production check must observe ECHILD"
        );
        assert!(
            !signal_authorized.attempted(),
            "ECHILD cannot authorize a group signal"
        );
        assert!(signals.is_empty(), "no numeric PID reached the signal sink");
        assert!(
            cleanup_result.is_none() && forced,
            "ECHILD must leave supervisor cleanup unproved"
        );
        assert!(
            owned_alive,
            "owned child must survive until fixture cleanup"
        );
        assert!(
            unrelated_alive,
            "unrelated child must survive until fixture cleanup"
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn mac_reaped_child_grants_no_later_numeric_group_signal() {
        use std::os::unix::process::CommandExt;

        let mut old_child = Command::new("/usr/bin/true")
            .process_group(0)
            .spawn()
            .expect("spawn exact test-owned child");
        mac_register_spawned_child(&old_child);
        let old_id = old_child.id();
        old_child
            .wait()
            .expect("reap old child before stale cleanup");
        assert!(
            supervisor_pipe::observe_owned_child_exit(&old_child).is_err(),
            "a reaped handle cannot authorize a later numeric group signal"
        );
        let mut unrelated = Command::new("/bin/sleep")
            .arg("5")
            .process_group(0)
            .spawn()
            .expect("spawn exact unrelated child");
        assert_ne!(old_id, unrelated.id(), "these are distinct owned children");
        let mut signal_diagnostic = None;
        terminate_process_tree(&mut old_child, old_id, &mut signal_diagnostic);
        assert_eq!(
            signal_diagnostic.as_deref(),
            Some("not_attempted_identity_unconfirmed")
        );
        let unrelated_status = unrelated.try_wait().expect("observe unrelated child");
        let _ = unrelated.kill();
        let _ = unrelated.wait();
        assert!(unrelated_status.is_none(), "stale PID must grant no signal");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn verifier_command_supervisor_returns_successful_direct_child_outcome() {
        let (receipt, child_pid) =
            run_direct_supervisor_probe("direct-child-success-probe", "/usr/bin/true", vec![], 5);
        assert!(receipt.passed, "successful child must pass: {receipt:?}");
        assert_eq!(receipt.execution_records.len(), 1);
        assert_eq!(receipt.execution_records[0].exit_code, Some(0));
        assert!(!receipt.execution_records[0].timed_out);
        assert_ne!(child_pid, 0);
        assert!(!std::path::PathBuf::from(format!("/proc/{child_pid}/stat")).exists());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn verifier_command_supervisor_records_nonzero_direct_child_exit() {
        let (receipt, child_pid) =
            run_direct_supervisor_probe("direct-child-failure-probe", "/usr/bin/false", vec![], 5);
        assert!(!receipt.passed, "nonzero child must fail: {receipt:?}");
        assert_eq!(receipt.execution_records.len(), 1);
        assert_eq!(receipt.execution_records[0].exit_code, Some(1));
        assert!(!receipt.execution_records[0].timed_out);
        assert_ne!(child_pid, 0);
        assert!(!std::path::PathBuf::from(format!("/proc/{child_pid}/stat")).exists());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn verifier_command_supervisor_cancels_and_reaps_timed_out_direct_child() {
        let (receipt, child_pid) = run_direct_supervisor_probe(
            "direct-child-timeout-probe",
            "/bin/sleep",
            vec!["30".into()],
            1,
        );

        assert!(!receipt.passed, "timed-out command must not pass");
        assert_eq!(receipt.execution_records.len(), 1);
        assert!(
            receipt.execution_records[0].timed_out,
            "expected the command timeout to be recorded: {:?}",
            receipt.execution_records[0]
        );
        assert_eq!(receipt.execution_records[0].exit_code, None);
        assert_ne!(child_pid, 0, "supervised command PID must be observed");
        assert!(
            !std::path::PathBuf::from(format!("/proc/{child_pid}/stat")).exists(),
            "supervisor must terminate and reap the timed-out direct child"
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn supervisor_task_capture_survives_replacement_of_the_running_binary() {
        const REPLACEMENT_PROBE: &str = "AI_COCKPIT_TEST_REPLACEMENT_PROBE";
        if let Some(executable) = std::env::var_os(REPLACEMENT_PROBE) {
            let executable = std::path::PathBuf::from(executable);
            let replacement = executable.with_extension("replacement");
            std::fs::write(&replacement, b"replacement").expect("write replacement fixture");
            std::fs::rename(&replacement, &executable).expect("replace probe executable");
            let directory = executable.parent().expect("private capture directory");
            let supervisor = VerificationSupervisorLaunch::for_current_executable(vec![
                "--exact".into(),
                "tests::verifier_supervisor_worker_entry".into(),
                "--nocapture".into(),
            ])
            .expect("resolve the running test executable")
            .with_test_environment("AI_COCKPIT_VERIFICATION_SUPERVISOR_TEST", "1")
            .with_task_output_capture(directory, 1024);
            let command = VerificationCommand::new(
                "after-replacement",
                "/bin/sh",
                vec!["-c".into(), "printf 'normal local output'".into()],
                VerificationReusePolicy::NeverReuse,
            )
            .with_timeout_seconds(5);
            let gate: ProcessStartGate = Arc::new(|_, spawn| spawn());
            let receipt = execute_bounded_with_process_observer_and_start_gate_supervised(
                vec![command],
                1,
                |_node_id, _process_id, _started| Ok(()),
                gate,
                supervisor,
            )
            .expect("execute the supervised local command");
            let record = &receipt.execution_records[0];
            assert!(
                receipt.passed,
                "local command failed after executable replacement: {record:?}",
            );
            assert!(
                record
                    .task_output_capture
                    .as_ref()
                    .is_some_and(|capture| capture.complete),
                "capture did not complete: {record:?}"
            );
            let (stdout, _) = task_output_capture_paths(directory, &record.node_id);
            assert_eq!(
                std::fs::read(stdout).expect("read capture"),
                b"normal local output"
            );
            return;
        }

        let directory = tempfile::tempdir().expect("create private probe directory");
        let executable = directory.path().join("replacement-probe");
        std::fs::copy(
            std::env::current_exe().expect("resolve test executable"),
            &executable,
        )
        .expect("copy test binary");
        let output = std::process::Command::new(&executable)
            .args([
                "--exact",
                "tests::supervisor_task_capture_survives_replacement_of_the_running_binary",
            ])
            .env(REPLACEMENT_PROBE, &executable)
            .output()
            .expect("run the isolated probe");
        assert!(
            output.status.success(),
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn supervisor_task_capture_retains_warning_after_inline_limit() {
        let directory = std::env::temp_dir().join(format!(
            "ai-cockpit-gate-capture-{}-{}",
            std::process::id(),
            unix_epoch_millis()
        ));
        std::fs::create_dir(&directory).expect("create capture directory");
        let executable = std::env::current_exe().expect("resolve test executable");
        let supervisor = VerificationSupervisorLaunch::test_harness(
            executable,
            vec![
                "--exact".into(),
                "tests::verifier_supervisor_worker_entry".into(),
                "--nocapture".into(),
            ],
        )
        .with_task_output_capture(directory.clone(), 1024 * 1024);
        let command = VerificationCommand::new(
            "late-warning-capture",
            "/bin/sh",
            vec![
                "-c".into(),
                "printf '%65540s' ''; printf '\\nwarning: late synthetic diagnostic\\n'; printf 'stderr marker\\n' >&2".into(),
            ],
            VerificationReusePolicy::NeverReuse,
        )
        .with_timeout_seconds(5);
        let gate: ProcessStartGate = Arc::new(|_, spawn| spawn());
        let receipt = execute_bounded_with_process_observer_and_start_gate_supervised(
            vec![command],
            1,
            |_node_id, _process_id, _started| Ok(()),
            gate,
            supervisor,
        )
        .expect("execute captured warning fixture");
        let record = &receipt.execution_records[0];
        assert!(record.stdout_truncated);
        let capture = record
            .task_output_capture
            .as_ref()
            .expect("task output capture record");
        assert!(capture.complete, "capture incomplete: {capture:?}");
        let (stdout_path, stderr_path) = task_output_capture_paths(&directory, &record.node_id);
        let stdout = std::fs::read(stdout_path).expect("read full captured stdout");
        let stderr = std::fs::read(stderr_path).expect("read full captured stderr");
        assert!(stdout.ends_with(b"warning: late synthetic diagnostic\n"));
        assert_eq!(stderr, b"stderr marker\n");
        std::fs::remove_dir_all(directory).expect("remove capture directory");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn supervisor_task_capture_preserves_clean_large_output_and_nonzero_status() {
        let directory = std::env::temp_dir().join(format!(
            "ai-cockpit-gate-clean-capture-{}-{}",
            std::process::id(),
            unix_epoch_millis()
        ));
        std::fs::create_dir(&directory).expect("create capture directory");
        let executable = std::env::current_exe().expect("resolve test executable");
        let supervisor = VerificationSupervisorLaunch::test_harness(
            executable,
            vec![
                "--exact".into(),
                "tests::verifier_supervisor_worker_entry".into(),
                "--nocapture".into(),
            ],
        )
        .with_task_output_capture(directory.clone(), 1024 * 1024);
        let command = VerificationCommand::new(
            "clean-large-capture",
            "/bin/sh",
            vec![
                "-c".into(),
                "printf '%100000s' ' '; printf 'clean stderr fixture\\n' >&2; exit 7".into(),
            ],
            VerificationReusePolicy::NeverReuse,
        )
        .with_timeout_seconds(5);
        let gate: ProcessStartGate = Arc::new(|_, spawn| spawn());
        let receipt = execute_bounded_with_process_observer_and_start_gate_supervised(
            vec![command],
            1,
            |_node_id, _process_id, _started| Ok(()),
            gate,
            supervisor,
        )
        .expect("execute large output fixture");
        let record = &receipt.execution_records[0];
        assert!(!receipt.passed);
        assert!(!record.passed);
        assert_eq!(record.exit_code, Some(7));
        assert!(record.stdout_truncated);
        let capture = record
            .task_output_capture
            .as_ref()
            .expect("task output capture record");
        assert!(capture.complete, "capture incomplete: {capture:?}");
        assert_eq!(capture.stdout.bytes_written, 100_000);
        let (stdout_path, stderr_path) = task_output_capture_paths(&directory, &record.node_id);
        let stdout = std::fs::read(stdout_path).expect("read full captured stdout");
        let stderr = std::fs::read(stderr_path).expect("read full captured stderr");
        assert_eq!(stdout.len(), 100_000);
        assert_eq!(stderr, b"clean stderr fixture\n");
        std::fs::remove_dir_all(directory).expect("remove capture directory");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn supervisor_task_capture_budget_overflow_fails_closed_after_draining() {
        let directory = std::env::temp_dir().join(format!(
            "ai-cockpit-gate-overflow-capture-{}-{}",
            std::process::id(),
            unix_epoch_millis()
        ));
        std::fs::create_dir(&directory).expect("create capture directory");
        let executable = std::env::current_exe().expect("resolve test executable");
        let supervisor = VerificationSupervisorLaunch::test_harness(
            executable,
            vec![
                "--exact".into(),
                "tests::verifier_supervisor_worker_entry".into(),
                "--nocapture".into(),
            ],
        )
        .with_task_output_capture(directory.clone(), 4096);
        let command = VerificationCommand::new(
            "overflow-capture",
            "/bin/sh",
            vec![
                "-c".into(),
                "printf '%10000s' ' '; printf 'drained\\n' >&2".into(),
            ],
            VerificationReusePolicy::NeverReuse,
        )
        .with_timeout_seconds(5);
        let gate: ProcessStartGate = Arc::new(|_, spawn| spawn());
        let receipt = execute_bounded_with_process_observer_and_start_gate_supervised(
            vec![command],
            1,
            |_node_id, _process_id, _started| Ok(()),
            gate,
            supervisor,
        )
        .expect("execute bounded overflow fixture");
        let record = &receipt.execution_records[0];
        assert!(!receipt.passed);
        assert!(!record.passed);
        let capture = record
            .task_output_capture
            .as_ref()
            .expect("task output capture record");
        assert!(!capture.complete);
        assert!(
            capture
                .stdout
                .bytes_written
                .saturating_add(capture.stderr.bytes_written)
                <= capture.max_bytes
        );
        assert!(capture.stdout.failure.is_some() || capture.stderr.failure.is_some());
        std::fs::remove_dir_all(directory).expect("remove capture directory");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn supervisor_task_capture_timeout_closes_files_and_fails() {
        let directory = std::env::temp_dir().join(format!(
            "ai-cockpit-gate-timeout-capture-{}-{}",
            std::process::id(),
            unix_epoch_millis()
        ));
        std::fs::create_dir(&directory).expect("create capture directory");
        let executable = std::env::current_exe().expect("resolve test executable");
        let supervisor = VerificationSupervisorLaunch::test_harness(
            executable,
            vec![
                "--exact".into(),
                "tests::verifier_supervisor_worker_entry".into(),
                "--nocapture".into(),
            ],
        )
        .with_task_output_capture(directory.clone(), 1024 * 1024);
        let command = VerificationCommand::new(
            "timeout-capture",
            "/bin/sh",
            vec!["-c".into(), "printf 'before timeout\\n'; sleep 30".into()],
            VerificationReusePolicy::NeverReuse,
        )
        .with_timeout_seconds(1);
        let gate: ProcessStartGate = Arc::new(|_, spawn| spawn());
        let receipt = execute_bounded_with_process_observer_and_start_gate_supervised(
            vec![command],
            1,
            |_node_id, _process_id, _started| Ok(()),
            gate,
            supervisor,
        )
        .expect("execute captured timeout fixture");
        let record = &receipt.execution_records[0];
        assert!(!receipt.passed);
        assert!(record.timed_out);
        let capture = record
            .task_output_capture
            .as_ref()
            .expect("task output capture record");
        assert!(capture.complete, "capture was not drained: {capture:?}");
        assert_eq!(
            capture.stdout.bytes_written,
            b"before timeout\n".len() as u64
        );
        let (stdout_path, stderr_path) = task_output_capture_paths(&directory, &record.node_id);
        assert!(std::fs::metadata(stdout_path).is_ok());
        assert!(std::fs::metadata(stderr_path).is_ok());
        std::fs::remove_dir_all(directory).expect("remove capture directory");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn supervisor_started_channel_failure_still_reaps_detached_child() {
        let marker = std::env::temp_dir().join(format!(
            "ai-cockpit-supervisor-start-channel-{}-{}.pid",
            std::process::id(),
            unix_epoch_millis()
        ));
        let _ = std::fs::remove_file(&marker);
        let executable = std::env::current_exe().expect("resolve test executable");
        let supervisor = VerificationSupervisorLaunch::test_harness(
            executable,
            vec![
                "--exact".into(),
                "tests::verifier_supervisor_worker_entry".into(),
                "--nocapture".into(),
                "--test-threads=1".into(),
            ],
        )
        .with_test_environment("AI_COCKPIT_VERIFICATION_SUPERVISOR_TEST_FAIL_STARTED", "1")
        .with_test_environment(
            "AI_COCKPIT_VERIFICATION_SUPERVISOR_TEST_MARKER",
            marker.clone().into_os_string(),
        );
        let command = VerificationCommand::new(
            "started-channel-failure-probe",
            "/bin/sh",
            vec![
                "-c".into(),
                "setsid /bin/sleep 30 >/dev/null 2>&1 & echo $! > \"$MARKER\"; wait".into(),
            ],
            VerificationReusePolicy::NeverReuse,
        )
        .with_environment(vec![("MARKER".into(), marker.as_os_str().to_owned())])
        .with_timeout_seconds(5);
        let gate: ProcessStartGate = Arc::new(|_, spawn| spawn());
        let receipt = execute_bounded_with_process_observer_and_start_gate_supervised(
            vec![command],
            1,
            |_node_id, _process_id, _started| Ok(()),
            gate,
            supervisor,
        )
        .expect("started-message failure must still produce a failed outcome");

        assert!(!receipt.passed);
        assert_eq!(receipt.execution_records.len(), 1);
        let stderr = decode_hex_bytes(&receipt.execution_records[0].stderr_hex)
            .expect("decode failed start-channel stderr");
        assert!(
            String::from_utf8_lossy(&stderr)
                .contains("injected verification supervisor Started channel failure")
        );
        let child_pid = std::fs::read_to_string(&marker)
            .expect("command wrote detached child PID before channel failure")
            .trim()
            .parse::<libc::pid_t>()
            .expect("parse detached PID");
        assert!(
            !std::path::PathBuf::from(format!("/proc/{child_pid}/stat")).exists(),
            "Started channel failure must not bypass descendant cleanup"
        );
        let _ = std::fs::remove_file(marker);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn supervisor_outcome_channel_failure_is_uncertain_after_cleanup() {
        let marker = std::env::temp_dir().join(format!(
            "ai-cockpit-supervisor-outcome-channel-{}-{}.pid",
            std::process::id(),
            unix_epoch_millis()
        ));
        let _ = std::fs::remove_file(&marker);
        let executable = std::env::current_exe().expect("resolve test executable");
        let supervisor = VerificationSupervisorLaunch::test_harness(
            executable,
            vec![
                "--exact".into(),
                "tests::verifier_supervisor_worker_entry".into(),
                "--nocapture".into(),
                "--test-threads=1".into(),
            ],
        )
        .with_test_environment("AI_COCKPIT_VERIFICATION_SUPERVISOR_TEST_FAIL_OUTCOME", "1");
        let command = VerificationCommand::new(
            "outcome-channel-failure-probe",
            "/bin/sh",
            vec![
                "-c".into(),
                "setsid /bin/sleep 30 >/dev/null 2>&1 & echo $! > \"$MARKER\"".into(),
            ],
            VerificationReusePolicy::NeverReuse,
        )
        .with_environment(vec![("MARKER".into(), marker.as_os_str().to_owned())])
        .with_timeout_seconds(5);
        let gate: ProcessStartGate = Arc::new(|_, spawn| spawn());
        let receipt = execute_bounded_with_process_observer_and_start_gate_supervised(
            vec![command],
            1,
            |_node_id, _process_id, _started| Ok(()),
            gate,
            supervisor,
        )
        .expect("a missing outcome remains a failed receipt");

        assert!(!receipt.passed);
        assert_eq!(receipt.execution_records.len(), 1);
        let stderr = decode_hex_bytes(&receipt.execution_records[0].stderr_hex)
            .expect("decode uncertain cleanup diagnostic");
        let stderr = String::from_utf8_lossy(&stderr);
        assert!(stderr.contains("cleanup_uncertain"), "{stderr}");
        assert!(stderr.contains("supervisor_outcome_channel"), "{stderr}");
        let child_pid = std::fs::read_to_string(&marker)
            .expect("command wrote detached child PID")
            .trim()
            .parse::<libc::pid_t>()
            .expect("parse detached PID");
        assert!(
            !std::path::PathBuf::from(format!("/proc/{child_pid}/stat")).exists(),
            "outcome-channel failure happens only after supervisor cleanup"
        );
        let _ = std::fs::remove_file(marker);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn supervisor_parent_disconnect_cancels_and_reaps_detached_child() {
        use std::os::unix::process::CommandExt;

        let capture_directory = std::env::temp_dir().join(format!(
            "ai-cockpit-supervisor-parent-disconnect-capture-{}-{}",
            std::process::id(),
            unix_epoch_millis()
        ));
        std::fs::create_dir(&capture_directory).expect("create capture directory");
        let marker = std::env::temp_dir().join(format!(
            "ai-cockpit-supervisor-parent-disconnect-{}-{}.pid",
            std::process::id(),
            unix_epoch_millis()
        ));
        let _ = std::fs::remove_file(&marker);
        let command = VerificationCommand::new(
            "parent-disconnect-probe",
            "/bin/sh",
            vec![
                "-c".into(),
                "setsid /bin/sleep 30 >/dev/null 2>&1 & echo $! > \"$MARKER\"; wait".into(),
            ],
            VerificationReusePolicy::NeverReuse,
        )
        .with_environment(vec![("MARKER".into(), marker.as_os_str().to_owned())])
        .with_timeout_seconds(5);
        let request = VerificationSupervisorRequest::from_command(
            &command,
            None,
            Some(SupervisorTaskOutputCapture {
                directory: capture_directory.clone(),
                max_bytes: 1024 * 1024,
            }),
        );
        let mut request_bytes = serde_json::to_vec(&request).expect("encode supervisor request");
        request_bytes.push(b'\n');
        let executable = std::env::current_exe().expect("resolve test executable");
        let mut worker = Command::new(executable)
            .args([
                "--exact",
                "tests::verifier_supervisor_worker_entry",
                "--nocapture",
                "--test-threads=1",
            ])
            .env("AI_COCKPIT_VERIFICATION_SUPERVISOR_TEST", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .process_group(0)
            .spawn()
            .expect("spawn isolated supervisor test worker");
        let mut stdin = worker.stdin.take().expect("worker stdin");
        stdin
            .write_all(&request_bytes)
            .and_then(|()| stdin.flush())
            .expect("send command request");
        let stderr = worker.stderr.take().expect("worker stderr");
        let (sender, receiver) = mpsc::sync_channel(4);
        let reader = std::thread::Builder::new()
            .name("test-supervisor-disconnect-reader".into())
            .spawn(move || read_supervisor_messages(stderr, sender))
            .expect("start response reader");
        assert!(matches!(
            receiver.recv_timeout(SUPERVISOR_STARTUP_DEADLINE),
            Ok(Ok(VerificationSupervisorMessage::Started {
                process_id: Some(_),
                error: None
            }))
        ));
        let marker_deadline = Instant::now() + Duration::from_secs(5);
        while !marker.exists() && Instant::now() < marker_deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        let child_pid = std::fs::read_to_string(&marker)
            .expect("detached child starts before parent disconnect")
            .trim()
            .parse::<libc::pid_t>()
            .expect("parse detached PID");
        drop(stdin);
        let outcome = loop {
            match receiver.recv_timeout(SUPERVISOR_PARENT_CLEANUP_GRACE) {
                Ok(Ok(VerificationSupervisorMessage::Outcome { outcome })) => break outcome,
                Ok(Ok(VerificationSupervisorMessage::Started { .. })) => continue,
                Ok(Ok(VerificationSupervisorMessage::Error { message })) => {
                    panic!("supervisor errored after parent disconnect: {message}")
                }
                Ok(Err(error)) => panic!("read disconnect outcome: {error}"),
                Err(error) => panic!("await disconnect outcome: {error}"),
            }
        };
        let status = worker.wait().expect("reap supervisor worker");
        reader.join().expect("join response reader");
        let outcome = ExecutionOutcome::try_from(*outcome).expect("decode outcome");
        assert!(status.success());
        assert!(!outcome.passed);
        assert!(outcome.cleanup_uncertain.is_none());
        let capture = outcome
            .task_output_capture
            .as_ref()
            .expect("captured output after parent disconnect");
        assert!(capture.complete, "capture did not drain: {capture:?}");
        let (stdout_path, stderr_path) = task_output_capture_paths(&capture_directory, &command.id);
        assert_eq!(
            std::fs::metadata(stdout_path)
                .expect("captured stdout")
                .len(),
            0
        );
        assert_eq!(
            std::fs::metadata(stderr_path)
                .expect("captured stderr")
                .len(),
            0
        );
        assert!(
            !std::path::PathBuf::from(format!("/proc/{child_pid}/stat")).exists(),
            "parent disconnect must cancel and reap the detached child"
        );
        let _ = std::fs::remove_file(marker);
        std::fs::remove_dir_all(capture_directory).expect("remove capture directory");
    }

    #[test]
    fn cleanup_uncertainty_stops_scheduler_before_unstarted_work() {
        let commands = vec![
            VerificationCommand::new(
                "a-cleanup",
                "true",
                Vec::new(),
                VerificationReusePolicy::NeverReuse,
            ),
            VerificationCommand::new(
                "b-next",
                "true",
                Vec::new(),
                VerificationReusePolicy::NeverReuse,
            ),
            VerificationCommand::new(
                "c-retry",
                "true",
                Vec::new(),
                VerificationReusePolicy::NeverReuse,
            ),
        ];
        let mut state = SchedulerState::new(commands, 3);
        let current = state.take_ready().expect("first command starts");
        let pending = state.commands.keys().cloned().collect::<BTreeSet<_>>();
        assert_eq!(pending.len(), 2);
        let mut outcome = ExecutionOutcome {
            spawned: true,
            passed: true,
            exit_code: Some(0),
            termination_signal: None,
            stdout: Vec::new(),
            stderr: Vec::new(),
            stdout_truncated: false,
            stderr_truncated: false,
            output_digest: None,
            output_truncated: false,
            timed_out: false,
            elapsed_ms: 1,
            timeout_seconds: current.timeout_seconds,
            deadline_ms: 0,
            cleanup_uncertain: None,
            task_output_capture: None,
        };
        let uncertainty = CleanupUncertainty {
            phase: "deadline".into(),
            reason: "injected bounded cleanup deadline".into(),
            remaining_pids: vec![424_242],
            remaining_pids_truncated: false,
        };
        let digest_before_metadata = execution_outcome_digest(&outcome);
        outcome.cleanup_uncertain = Some(uncertainty.clone());
        assert_eq!(
            execution_outcome_digest(&outcome),
            digest_before_metadata,
            "the cleanup metadata itself is outside the existing digest identity"
        );
        outcome.cleanup_uncertain = None;
        apply_cleanup_uncertainty(&mut outcome, uncertainty);
        let diagnostic = String::from_utf8_lossy(&outcome.stderr);
        assert!(diagnostic.contains("cleanup_uncertain"));
        assert!(diagnostic.contains("424242"));
        assert!(!outcome.passed);
        state.complete(&current.id, false, current.resource_weight, outcome);

        assert!(state.cleanup_uncertain);
        assert!(!state.metrics.passed);
        assert!(state.take_ready().is_none(), "no later command may start");
        assert_eq!(state.completed, state.total);
        assert!(pending.is_subset(&state.blocked));
        assert!(
            state.metrics.outcomes[&current.id]
                .cleanup_uncertain
                .as_ref()
                .expect("retain cleanup uncertainty")
                .remaining_pids
                .contains(&424_242)
        );
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn verifier_supervisor_worker_entry() {
        if std::env::var("AI_COCKPIT_VERIFICATION_SUPERVISOR_TEST").as_deref() != Ok("1") {
            return;
        }
        if let Err(error) = run_verification_supervisor_stdio() {
            eprintln!("verification supervisor worker failed: {error}");
            std::process::exit(1);
        }
    }

    #[test]
    fn supervisor_message_reader_rejects_eof_after_start_without_outcome() {
        let (sender, receiver) = mpsc::sync_channel(2);
        let started = VerificationSupervisorMessage::Started {
            process_id: Some(123),
            error: None,
        };
        let mut bytes = serde_json::to_vec(&started).expect("encode start message");
        bytes.push(b'\n');

        read_supervisor_messages(std::io::Cursor::new(bytes), sender);

        assert!(matches!(
            receiver
                .recv()
                .expect("read start message")
                .expect("valid start"),
            VerificationSupervisorMessage::Started {
                process_id: Some(123),
                error: None,
            }
        ));
        assert_eq!(
            receiver
                .recv()
                .expect("read EOF error")
                .expect_err("missing outcome must fail closed"),
            "verification supervisor closed before its outcome"
        );
    }

    #[test]
    fn supervisor_outcome_message_roundtrips_u128_boundaries() {
        let outcome = ExecutionOutcome {
            spawned: true,
            passed: false,
            exit_code: None,
            termination_signal: Some(9),
            stdout: vec![0, 255],
            stderr: vec![1, 128],
            stdout_truncated: false,
            stderr_truncated: true,
            output_digest: Some("sha256:probe".into()),
            output_truncated: true,
            timed_out: true,
            elapsed_ms: u128::MAX,
            timeout_seconds: 900,
            deadline_ms: u128::MAX - 1,
            cleanup_uncertain: None,
            task_output_capture: None,
        };
        let expected_digest = execution_outcome_digest(&outcome);
        let encoded = serde_json::to_vec(&VerificationSupervisorMessage::Outcome {
            outcome: Box::new(outcome.clone().into()),
        })
        .expect("encode supervisor outcome");
        let decoded = serde_json::from_slice::<VerificationSupervisorMessage>(&encoded)
            .expect("decode supervisor outcome with exact u128 values");

        let VerificationSupervisorMessage::Outcome { outcome: wire } = decoded else {
            panic!("expected an outcome message");
        };
        let outcome = ExecutionOutcome::try_from(*wire).expect("restore exact outcome values");
        assert_eq!(outcome.elapsed_ms, u128::MAX);
        assert_eq!(outcome.deadline_ms, u128::MAX - 1);
        assert_eq!(execution_outcome_digest(&outcome), expected_digest);
    }

    #[test]
    fn supervisor_outcome_wire_rejects_invalid_u128_values() {
        let outcome = ExecutionOutcome {
            spawned: true,
            passed: true,
            exit_code: Some(0),
            termination_signal: None,
            stdout: Vec::new(),
            stderr: Vec::new(),
            stdout_truncated: false,
            stderr_truncated: false,
            output_digest: None,
            output_truncated: false,
            timed_out: false,
            elapsed_ms: 0,
            timeout_seconds: 1,
            deadline_ms: 0,
            cleanup_uncertain: None,
            task_output_capture: None,
        };

        let mut negative = VerificationSupervisorOutcomeWire::from(outcome.clone());
        negative.elapsed_ms = "-1".into();
        let error = ExecutionOutcome::try_from(negative).expect_err("negative must be rejected");
        assert!(error.contains("canonical unsigned decimal"));

        let mut overflow = VerificationSupervisorOutcomeWire::from(outcome.clone());
        overflow.deadline_ms = "340282366920938463463374607431768211456".into();
        let error = ExecutionOutcome::try_from(overflow).expect_err("overflow must be rejected");
        assert!(error.contains("exceeds the supported u128 range"));

        let mut non_string_number = serde_json::to_value(VerificationSupervisorMessage::Outcome {
            outcome: Box::new(VerificationSupervisorOutcomeWire::from(outcome)),
        })
        .expect("encode valid outcome envelope");
        non_string_number["outcome"]["elapsed_ms"] = serde_json::json!(-1);
        assert!(
            serde_json::from_value::<VerificationSupervisorMessage>(non_string_number).is_err()
        );
    }
}

#[cfg(all(test, target_os = "linux"))]
mod supervisor_finalization_tests {
    use super::*;
    use std::os::unix::process::CommandExt;

    const FIXTURE: &str = "AI_COCKPIT_FINALIZATION_FIXTURE";
    const SCENARIO: &str = "AI_COCKPIT_FINALIZATION_SCENARIO";
    const HOLDER_RECORD: &str = "AI_COCKPIT_FINALIZATION_HOLDER_RECORD";
    const HOLDER_NONCE: &str = "AI_COCKPIT_FINALIZATION_HOLDER_NONCE";

    #[derive(Serialize, Deserialize)]
    struct HolderRecord {
        nonce: String,
        holder_pid: libc::pid_t,
        original_parent_pid: libc::pid_t,
        start_time_ticks: u64,
    }

    fn hard_deadline(seconds: u64) {
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(seconds));
            unsafe { libc::_exit(97) };
        });
    }

    fn finite_holder(detach: bool) {
        let pid = unsafe { libc::fork() };
        assert!(pid >= 0, "fork finite pipe holder");
        if pid == 0 {
            unsafe {
                if detach && libc::setsid() < 0 {
                    libc::_exit(96);
                }
                libc::close(0);
                libc::close(1);
                let mut remaining = libc::timespec {
                    tv_sec: 3,
                    tv_nsec: 0,
                };
                loop {
                    let mut next = libc::timespec {
                        tv_sec: 0,
                        tv_nsec: 0,
                    };
                    if libc::nanosleep(&remaining, &mut next) == 0 {
                        break;
                    }
                    if *libc::__errno_location() != libc::EINTR {
                        libc::_exit(95);
                    }
                    remaining = next;
                }
                libc::_exit(0);
            }
        }
        let identity = observe_verification_process(pid)
            .expect("observe newly forked holder")
            .expect("holder exists before publishing identity");
        assert_eq!(
            identity.parent_process_id,
            std::process::id() as libc::pid_t
        );
        let record = HolderRecord {
            nonce: std::env::var(HOLDER_NONCE).expect("private holder nonce"),
            holder_pid: pid,
            original_parent_pid: identity.parent_process_id,
            start_time_ticks: identity.start_time_ticks,
        };
        let path = std::env::var_os(HOLDER_RECORD).expect("private holder record path");
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .expect("publish exact holder identity once");
        file.write_all(&serde_json::to_vec(&record).expect("holder identity bytes"))
            .expect("publish complete holder identity");
    }

    #[test]
    fn finalization_fixture() {
        let Ok(mode) = std::env::var(FIXTURE) else {
            return;
        };
        hard_deadline(4);
        if mode == "silent" {
            std::thread::sleep(Duration::from_secs(3));
            std::process::exit(0);
        }
        let mut request = Vec::new();
        std::io::stdin()
            .lock()
            .take((MAX_SUPERVISOR_REQUEST_BYTES + 1) as u64)
            .read_until(b'\n', &mut request)
            .expect("read bounded fixture request");
        assert!(request.len() <= MAX_SUPERVISOR_REQUEST_BYTES && request.last() == Some(&b'\n'));
        if mode == "disconnect" {
            write_supervisor_start_message(Some(std::process::id()), None).expect("Started");
            let mut byte = [0_u8; 1];
            assert_eq!(
                std::io::stdin().lock().read(&mut byte).expect("await EOF"),
                0
            );
            std::process::exit(0);
        }
        if mode != "invalid-notspawned" {
            write_supervisor_start_message(Some(std::process::id()), None).expect("Started");
        }
        if mode == "partial-frame" || mode == "oversize" {
            let mut stderr = std::io::stderr().lock();
            if mode == "partial-frame" {
                stderr
                    .write_all(b"{\"messageType\":\"outcome\"")
                    .expect("partial frame");
            } else {
                stderr
                    .write_all(&vec![b'x'; MAX_SUPERVISOR_RESPONSE_BYTES + 1])
                    .expect("oversize frame");
            }
            stderr.flush().expect("fixture framing bytes");
            std::process::exit(0);
        }
        if mode == "duplicates" {
            for _ in 0..8 {
                write_supervisor_start_message(Some(std::process::id()), None)
                    .expect("duplicate Started");
            }
            std::thread::sleep(Duration::from_secs(3));
            std::process::exit(0);
        }
        if mode == "held-pipe" || mode == "terminal-held" {
            finite_holder(true);
        }
        if mode == "terminal-held"
            || mode == "large-outcome"
            || mode == "invalid-notspawned"
            || mode == "invalid-cleanup"
            || mode == "terminal-trailing"
        {
            let outcome = ExecutionOutcome {
                spawned: mode != "invalid-notspawned",
                passed: true,
                exit_code: Some(0),
                termination_signal: None,
                stdout: if mode == "large-outcome" {
                    vec![0; MAX_CAPTURE_BYTES_PER_STREAM]
                } else {
                    Vec::new()
                },
                stderr: if mode == "large-outcome" {
                    vec![1; MAX_CAPTURE_BYTES_PER_STREAM]
                } else {
                    Vec::new()
                },
                stdout_truncated: false,
                stderr_truncated: false,
                output_digest: None,
                output_truncated: false,
                timed_out: false,
                elapsed_ms: 1,
                timeout_seconds: 1,
                deadline_ms: 1,
                cleanup_uncertain: if mode == "invalid-cleanup" {
                    Some(parent_cleanup_uncertainty(
                        "fixture-inconsistent",
                        "synthetic contradictory protocol payload",
                        &[],
                    ))
                } else {
                    None
                },
                task_output_capture: None,
            };
            let response = serde_json::to_vec(&VerificationSupervisorMessage::Outcome {
                outcome: Box::new(outcome.into()),
            })
            .expect("terminal frame");
            let mut stderr = std::io::stderr().lock();
            write_supervisor_outcome_message(&response, &mut stderr).expect("write terminal frame");
            if mode == "terminal-trailing" {
                stderr
                    .write_all(b"unexpected trailing data\n")
                    .expect("trailing bytes");
                stderr.flush().expect("trailing flush");
            }
        }
        std::process::exit(0);
    }

    fn fixture_child(mode: &str) -> Child {
        let child = Command::new(std::env::current_exe().expect("test executable"))
            .args([
                "--exact",
                "supervisor_finalization_tests::finalization_fixture",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(FIXTURE, mode)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .process_group(0)
            .spawn()
            .expect("spawn exact owned finite helper");
        #[cfg(target_os = "macos")]
        mac_register_spawned_child(&child);
        child
    }

    fn finish_owned_fixture(mut child: Child) {
        drop(child.stdin.take());
        if child.try_wait().expect("owned child status").is_none() {
            let _ = child.kill();
        }
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if child.try_wait().expect("exact fixture reap").is_some() {
                break;
            }
            assert!(Instant::now() < deadline, "fixture teardown failed to reap");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn injected_wait_error(_: &mut Child) -> std::io::Result<bool> {
        Err(std::io::Error::from_raw_os_error(libc::ECHILD))
    }
    fn injected_running(_: &mut Child) -> std::io::Result<bool> {
        Ok(false)
    }
    fn injected_interrupted(_: &mut Child) -> std::io::Result<bool> {
        Err(std::io::Error::from_raw_os_error(libc::EINTR))
    }
    fn withheld_reap(_: &mut Child) -> std::io::Result<Option<std::process::ExitStatus>> {
        Ok(None)
    }

    #[test]
    fn observation_error_does_not_signal_the_live_owned_child() {
        let mut child = fixture_child("silent");
        let pid = child.id();
        let mut forced = false;
        let result = wait_supervisor_cleanup_with_operations(
            &mut child,
            pid,
            Duration::from_millis(80),
            &mut forced,
            None,
            injected_wait_error,
            Child::try_wait,
        );
        let still_alive = child
            .try_wait()
            .expect("actual owned child status")
            .is_none();
        finish_owned_fixture(child);
        assert!(
            result.is_none() && forced && still_alive,
            "injected ownership loss must be unknown, not signal/reap success"
        );
    }

    #[test]
    fn withheld_reap_expires_without_a_blocking_wait_fallback() {
        let mut child = fixture_child("silent");
        let pid = child.id();
        let mut forced = false;
        let started = Instant::now();
        let result = wait_supervisor_cleanup_with_operations(
            &mut child,
            pid,
            Duration::from_millis(80),
            &mut forced,
            None,
            injected_running,
            withheld_reap,
        );
        let elapsed = started.elapsed();
        finish_owned_fixture(child);
        assert!(
            result.is_none() && forced,
            "withheld reap must remain unknown"
        );
        assert!(
            elapsed < Duration::from_millis(500),
            "cleanup took {elapsed:?}"
        );
    }

    #[test]
    fn repeated_wait_interruption_cannot_reset_the_cleanup_deadline() {
        let mut child = fixture_child("silent");
        let pid = child.id();
        let mut forced = false;
        let started = Instant::now();
        let result = wait_supervisor_cleanup_with_operations(
            &mut child,
            pid,
            Duration::from_millis(80),
            &mut forced,
            None,
            injected_interrupted,
            withheld_reap,
        );
        let elapsed = started.elapsed();
        let still_alive = child
            .try_wait()
            .expect("actual owned child status")
            .is_none();
        finish_owned_fixture(child);
        assert!(result.is_none() && forced && still_alive);
        assert!(
            elapsed < Duration::from_millis(500),
            "cleanup took {elapsed:?}"
        );
    }

    #[test]
    fn parent_disconnect_without_outcome_stays_unknown_after_natural_helper_exit() {
        let mut child = fixture_child("disconnect");
        let pid = child.id();
        let (messages, reader) =
            supervisor_message_transport(child.stderr.take().expect("stderr")).expect("transport");
        let command = VerificationCommand::new(
            "disconnect-control-probe",
            "/usr/bin/true",
            Vec::new(),
            VerificationReusePolicy::NeverReuse,
        );
        let mut request = serde_json::to_vec(&VerificationSupervisorRequest::from_command(
            &command, None, None,
        ))
        .expect("request");
        request.push(b'\n');
        let started = exchange_verification_supervisor_startup(
            child.stdin.as_mut(),
            &request,
            &messages,
            Duration::from_secs(1),
        );
        drop(child.stdin.take());
        let mut forced = false;
        let status = wait_supervisor_cleanup(
            &mut child,
            pid,
            Duration::from_secs(3),
            &mut forced,
            Some(&messages),
        );
        let mut reader = reader;
        join_startup_reader(&mut reader);
        finish_owned_fixture(child);
        assert!(matches!(
            started,
            Ok(VerificationSupervisorMessage::Started { .. })
        ));
        assert!(
            status.is_some_and(|status| status.success()) && forced,
            "EOF-triggered natural helper exit without Outcome is not complete proof"
        );
    }

    fn assert_pipe_framing_error(mode: &str, expected: &[&str]) {
        let mut child = fixture_child(mode);
        let pid = child.id();
        let (messages, mut reader) =
            supervisor_message_transport(child.stderr.take().expect("stderr")).expect("transport");
        let command = VerificationCommand::new(
            "framing-control-probe",
            "/usr/bin/true",
            Vec::new(),
            VerificationReusePolicy::NeverReuse,
        );
        let mut request = serde_json::to_vec(&VerificationSupervisorRequest::from_command(
            &command, None, None,
        ))
        .expect("request");
        request.push(b'\n');
        let first = exchange_verification_supervisor_startup(
            child.stdin.as_mut(),
            &request,
            &messages,
            Duration::from_secs(1),
        );
        let error = match first {
            Ok(VerificationSupervisorMessage::Started { .. }) => {
                match messages.recv_timeout(Duration::from_secs(2)) {
                    Ok(Err(error)) => Some(error),
                    _ => None,
                }
            }
            Err(VerificationSupervisorStartupError::Message(error)) => Some(error),
            _ => None,
        };
        drop(child.stdin.take());
        let mut forced = false;
        let _ = wait_supervisor_cleanup(
            &mut child,
            pid,
            Duration::from_secs(2),
            &mut forced,
            Some(&messages),
        );
        join_startup_reader(&mut reader);
        finish_owned_fixture(child);
        assert!(
            error
                .as_ref()
                .is_some_and(|error| expected.iter().any(|word| error.contains(word))),
            "actual pipe must return the framing failure, not Outcome/timeout: {mode}: {error:?}"
        );
    }

    #[test]
    fn partial_frame_eof_is_rejected_by_the_actual_pipe_transport() {
        assert_pipe_framing_error("partial-frame", &["complete", "unterminated"]);
    }
    #[test]
    fn bytes_after_terminal_are_rejected_by_the_actual_pipe_transport() {
        assert_pipe_framing_error("terminal-trailing", &["terminal"]);
    }
    #[test]
    fn aggregate_byte_limit_is_enforced_by_the_actual_pipe_transport() {
        assert_pipe_framing_error("oversize", &["byte limit"]);
    }

    #[test]
    fn contradictory_success_wire_states_are_rejected_without_changing_truncation_semantics() {
        fn valid() -> VerificationSupervisorOutcomeWire {
            ExecutionOutcome {
                spawned: true,
                passed: true,
                exit_code: Some(0),
                termination_signal: None,
                stdout: Vec::new(),
                stderr: Vec::new(),
                stdout_truncated: false,
                stderr_truncated: false,
                output_digest: None,
                output_truncated: false,
                timed_out: false,
                elapsed_ms: 1,
                timeout_seconds: 1,
                deadline_ms: 1,
                cleanup_uncertain: None,
                task_output_capture: None,
            }
            .into()
        }
        type Mutate = fn(&mut VerificationSupervisorOutcomeWire);
        let cases: [(&str, Mutate); 6] = [
            ("not-spawned", |wire| wire.spawned = false),
            ("cleanup-uncertain", |wire| {
                wire.cleanup_uncertain = Some(parent_cleanup_uncertainty(
                    "fixture",
                    "inconsistent wire",
                    &[],
                ))
            }),
            ("timed-out", |wire| wire.timed_out = true),
            ("missing-exit", |wire| wire.exit_code = None),
            ("nonzero-exit", |wire| wire.exit_code = Some(1)),
            ("signalled", |wire| {
                wire.termination_signal = Some(libc::SIGKILL)
            }),
        ];
        for (name, mutate) in cases {
            let mut wire = valid();
            mutate(&mut wire);
            assert!(
                ExecutionOutcome::try_from(wire).is_err(),
                "invalid success invariant: {name}"
            );
        }
        let mut truncated = valid();
        truncated.stdout_truncated = true;
        truncated.output_truncated = true;
        assert!(
            ExecutionOutcome::try_from(truncated)
                .expect("existing truncation semantics")
                .passed
        );
    }

    fn run_isolated_scenario(scenario: &str) {
        let child = Command::new(std::env::current_exe().expect("test executable"))
            .args([
                "--exact",
                "supervisor_finalization_tests::finalization_scenario",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(SCENARIO, scenario)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("isolated scenario");
        let mut child = child;
        let deadline = Instant::now() + Duration::from_secs(10);
        let status = loop {
            if let Some(status) = child.try_wait().expect("scenario status") {
                break status;
            }
            assert!(
                Instant::now() < deadline,
                "scenario exceeded independent watchdog"
            );
            std::thread::sleep(Duration::from_millis(10));
        };
        assert!(
            status.success(),
            "isolated scenario failed: {scenario}: {status}"
        );
    }

    #[test]
    fn held_control_pipe_cannot_extend_outer_cleanup_to_holder_ttl() {
        run_isolated_scenario("held-pipe");
    }
    #[test]
    fn terminal_outcome_with_a_held_pipe_is_not_green() {
        run_isolated_scenario("terminal-held");
    }
    #[test]
    fn duplicate_started_cannot_deadlock_reader_send_or_join() {
        run_isolated_scenario("duplicates");
    }
    #[test]
    fn large_outcome_is_drained_while_waiting_for_worker_exit() {
        run_isolated_scenario("large-outcome");
    }
    #[test]
    fn not_spawned_but_passed_outcome_is_rejected_after_natural_eof() {
        run_isolated_scenario("invalid-notspawned");
    }
    #[test]
    fn cleanup_uncertain_but_passed_outcome_is_rejected_after_natural_eof() {
        run_isolated_scenario("invalid-cleanup");
    }

    #[test]
    fn finalization_scenario() {
        let Ok(scenario) = std::env::var(SCENARIO) else {
            return;
        };
        hard_deadline(8);
        initialize_composition_supervisor_backend().expect("dedicated Linux scenario subreaper");
        let nonce = new_composition_run_nonce();
        let record_path = std::env::temp_dir().join(format!(
            "cockpit-finalization-holder-{}-{nonce}.json",
            std::process::id()
        ));
        assert!(!record_path.exists());
        let launch = VerificationSupervisorLaunch::test_harness(
            std::env::current_exe().expect("test executable"),
            vec![
                "--exact".into(),
                "supervisor_finalization_tests::finalization_fixture".into(),
                "--nocapture".into(),
                "--test-threads=1".into(),
            ],
        )
        .with_test_environment(FIXTURE, scenario.clone())
        .with_test_environment(HOLDER_RECORD, record_path.as_os_str())
        .with_test_environment(HOLDER_NONCE, nonce.clone());
        let command = VerificationCommand::new(
            "finalization-control-probe",
            "/usr/bin/true",
            Vec::new(),
            VerificationReusePolicy::NeverReuse,
        )
        .with_timeout_seconds(1);
        let started = Instant::now();
        let helper_id = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let helper_id_for_gate = Arc::clone(&helper_id);
        let gate: ProcessStartGate = Arc::new(move |_id, spawn| {
            let child = spawn()?;
            helper_id_for_gate.store(child.id(), Ordering::Release);
            Ok(child)
        });
        let outcome = execute_supervised_captured(&command, None, Some(&gate), &launch);
        let elapsed = started.elapsed();
        let cap = if scenario == "duplicates" {
            Duration::from_secs(4)
        } else {
            Duration::from_millis(2600)
        };
        let fixture_deadline = Instant::now() + Duration::from_secs(4);
        if scenario == "held-pipe" || scenario == "terminal-held" {
            let bytes = std::fs::read(&record_path).expect("exact holder registration");
            assert!(bytes.len() < 4096);
            let record: HolderRecord = serde_json::from_slice(&bytes).expect("holder registration");
            assert_eq!(record.nonce, nonce);
            assert_eq!(
                record.original_parent_pid as u32,
                helper_id.load(Ordering::Acquire)
            );
            let current = observe_verification_process(record.holder_pid)
                .expect("current holder identity")
                .expect("unreaped holder identity still exists");
            assert_eq!(current.start_time_ticks, record.start_time_ticks);
            assert_eq!(current.parent_process_id, std::process::id() as libc::pid_t);
            loop {
                let mut status = 0;
                let reaped =
                    unsafe { libc::waitpid(record.holder_pid, &mut status, libc::WNOHANG) };
                if reaped == record.holder_pid {
                    assert!(
                        libc::WIFEXITED(status) && libc::WEXITSTATUS(status) == 0,
                        "detached fixture holder must expire itself, not be Runtime-killed"
                    );
                    break;
                }
                assert_eq!(reaped, 0, "unexpected exact-holder wait error");
                assert!(
                    Instant::now() < fixture_deadline,
                    "registered finite holder did not finish"
                );
                std::thread::sleep(Duration::from_millis(10));
            }
            std::fs::remove_file(&record_path).expect("remove own private holder record");
        } else {
            assert!(
                !record_path.exists(),
                "scenario unexpectedly created a holder"
            );
        }
        let mut unknown: libc::siginfo_t = unsafe { std::mem::zeroed() };
        let all = unsafe {
            libc::waitid(
                libc::P_ALL,
                0,
                &mut unknown,
                libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
            )
        };
        assert!(
            all < 0 && std::io::Error::last_os_error().raw_os_error() == Some(libc::ECHILD),
            "unknown live or unreaped child remains; do not rescue it as a passing fixture"
        );
        if scenario == "large-outcome" {
            assert!(
                outcome.passed && outcome.cleanup_uncertain.is_none(),
                "complete synthetic control payload should drain before helper exit"
            );
        } else {
            assert!(
                !outcome.passed && outcome.cleanup_uncertain.is_some(),
                "incomplete control boundary must remain unknown"
            );
        }
        assert!(
            elapsed < cap,
            "outer finalization exceeded its bound: {elapsed:?}"
        );
    }
}

#[cfg(test)]
mod local_node_input_identity_tests {
    use super::*;
    fn command() -> VerificationCommand {
        VerificationCommand::new(
            "canonical",
            "program",
            vec!["argument".into()],
            VerificationReusePolicy::NeverReuse,
        )
        .with_cleared_environment()
        .with_environment(vec![
            ("FIRST".into(), "private-value-never-serialized".into()),
            ("SECOND".into(), "two".into()),
        ])
        .with_current_dir(std::env::temp_dir())
        .with_timeout_seconds(37)
    }
    #[test]
    fn local_node_input_preserves_every_execution_dimension_without_raw_environment() {
        let base = command();
        let identity = base.input_identity();
        let encoded = serde_json::to_string(&identity).unwrap();
        assert!(!encoded.contains("private-value-never-serialized"));
        for changed in [
            command().with_timeout_seconds(38),
            command().with_resource_weight(2),
            command().with_current_dir("other"),
            command().with_dependencies(vec!["upstream".into()]),
            command().with_environment(vec![
                ("FIRST".into(), "changed".into()),
                ("SECOND".into(), "two".into()),
            ]),
            command().with_environment(vec![
                ("SECOND".into(), "two".into()),
                ("FIRST".into(), "private-value-never-serialized".into()),
            ]),
        ] {
            assert_ne!(changed.input_identity(), identity);
        }
        let mut inherited = command();
        inherited.clear_environment = false;
        assert_ne!(inherited.input_identity(), identity);
        let mut alias = command();
        alias.id = "other-node".into();
        assert_eq!(
            alias.input_identity(),
            identity,
            "node association is not physical input identity"
        );
    }
}
