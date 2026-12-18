pub use cockpit_evidence::cargo_suite_evidence;

pub mod action_runtime_policy;
pub mod benchmark_stats;
pub mod composition;
mod composition_outcome_rule;
pub mod development_cycle_cost;
pub mod documentation_budget;
pub mod documentation_reader;
pub mod gate_plan;
mod gate_scope_matching;
mod gate_wire_schema;
mod github_dispatch_identity;
pub mod github_dispatch_observation;
pub mod github_release_test_attempt;
pub mod historical_parity;
pub mod incremental_impact;
pub mod onboarding;
pub mod parity_inputs;
pub mod promotion_projection;
pub mod promotion_receipt;
pub mod reference_examples;
pub mod release_diagnostic_terminal;
pub mod resource_finalization_documents;
pub mod retirement_policy;
pub mod runtime_benchmark_scenarios;
pub mod serial_child_resource_usage;
mod timeout_cleanup_reconciliation_rule;
pub mod toml_source_comments;
mod workflow_launch;
pub mod workflow_structure;
#[cfg(target_os = "linux")]
pub mod workspace_trace;
pub mod yaml_source_comments;

pub use composition::{
    CompositionAttempt, CompositionCleanupDisposition, CompositionCommand, CompositionError,
    CompositionExecutionOutcome, CompositionExecutionRecord, CompositionIdentity, CompositionInput,
    CompositionParentCatalog, CompositionParentCleanup, CompositionParentEvent,
    CompositionParentIdentity, CompositionParentObservation, CompositionParentObservationFacts,
    CompositionParentView, CompositionPrecondition, CompositionProcessIdentity,
    CompositionRegisteredScope, CompositionSupervisorBackend, CompositionSupervisorControl,
    CompositionSupervisorLaunch, CompositionSupervisorReady, CompositionSupervisorReceipt,
    CompositionSupervisorReply, OwnerInterruptionGuard, ReuseDecision, ReuseDecisionKind,
    classify_reuse, composition_attempt_record_name_matches, composition_commands_digest,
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

#[cfg(windows)]
#[path = "execution/windows_owned_process.rs"]
pub mod windows_owned_process;
#[cfg(windows)]
use windows_owned_process::resume_suspended_process;
#[cfg(windows)]
pub use windows_owned_process::{WindowsProcessTree, spawn_owned_windows_command};

#[path = "execution/native_process.rs"]
mod native_process;
pub use native_process::*;

#[cfg(target_os = "macos")]
thread_local! {
    static MAC_SPAWN_IDENTITIES: std::cell::RefCell<std::collections::HashMap<u32, Option<MacOwnedChildIdentity>>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

#[path = "execution/performance.rs"]
mod performance;
pub use performance::*;

#[path = "execution/policy_planning.rs"]
mod policy_planning;
pub use policy_planning::*;

#[path = "execution/receipt.rs"]
mod receipt;
pub use receipt::*;

#[path = "execution/command_plan.rs"]
mod command_plan;
pub use command_plan::*;

#[path = "execution/single_flight.rs"]
mod single_flight;
pub use single_flight::*;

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

#[path = "execution/scheduler.rs"]
mod scheduler;
pub use scheduler::*;

#[path = "execution/supervisor_protocol.rs"]
mod supervisor_protocol;
pub use supervisor_protocol::*;

#[path = "execution/supervisor_worker.rs"]
mod supervisor_worker;
pub use supervisor_worker::*;

#[cfg(all(test, target_os = "macos"))]
#[path = "execution/retained_owner_cleanup_tests.rs"]
mod retained_owner_cleanup_tests;

#[path = "execution/supervisor_owner.rs"]
mod supervisor_owner;
use supervisor_owner::*;

#[cfg(all(test, unix))]
#[path = "execution/supervisor_startup_channel_tests.rs"]
mod supervisor_startup_channel_tests;

#[cfg(all(test, target_os = "macos"))]
mod macos_native_test_process;

#[cfg(test)]
#[path = "execution/tests.rs"]
mod tests;

#[cfg(all(test, target_os = "linux"))]
#[path = "execution/supervisor_finalization_tests.rs"]
mod supervisor_finalization_tests;

#[cfg(test)]
#[path = "execution/local_node_input_identity_tests.rs"]
mod local_node_input_identity_tests;

pub mod source_coverage;

pub mod committed_gate_manifest;
pub mod diagnostic_case_projection;
pub mod verification_case_catalog;
