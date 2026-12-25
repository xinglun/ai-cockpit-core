use crate::{
    ExecutionError, ObservedCommandResult, ProcessAdmissionCheck, ProcessStartGate,
    VerificationCommand, VerificationExecutionRecord, VerificationReusePolicy,
    execute_bounded_with_process_observer_and_start_gate,
};
use cockpit_core::Digest;
use cockpit_protocol::{CompositionBinding, RuntimeCapabilityError};
use serde::{Deserialize, Serialize};
use sha2::{Digest as Sha2Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
#[cfg(unix)]
use std::ffi::CString;
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
#[cfg(unix)]
use std::io::Read;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
#[cfg(unix)]
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
#[cfg(any(target_os = "linux", target_os = "macos"))]
use std::time::{Duration, Instant};
use std::time::{SystemTime, UNIX_EPOCH};
use thiserror::Error;

pub const COMPOSITION_SCHEMA_VERSION: u32 = 3;
const COMPOSITION_BINDING_SCHEMA_VERSION: u32 = 1;
const PROCESS_OBSERVATION_SCHEMA_VERSION: u32 = 1;
const MAX_OUTPUT_BYTES: usize = 64 * 1024;
static NEXT_COMPOSITION_PARENT_SEQUENCE: AtomicU64 = AtomicU64::new(0);

static OWNER_INTERRUPTION_SIGNAL: AtomicI32 = AtomicI32::new(0);

#[cfg(unix)]
struct OwnerInterruptionHandlerState {
    active_guards: usize,
    previous_actions: Vec<(libc::c_int, libc::sigaction)>,
}

#[cfg(unix)]
static OWNER_INTERRUPTION_HANDLER_STATE: Mutex<OwnerInterruptionHandlerState> =
    Mutex::new(OwnerInterruptionHandlerState {
        active_guards: 0,
        previous_actions: Vec::new(),
    });

#[cfg(unix)]
extern "C" fn record_owner_interruption_signal(signal: libc::c_int) {
    let _ =
        OWNER_INTERRUPTION_SIGNAL.compare_exchange(0, signal, Ordering::SeqCst, Ordering::SeqCst);
}

pub struct OwnerInterruptionGuard;

impl OwnerInterruptionGuard {
    pub fn install() -> Result<Self, CompositionError> {
        #[cfg(unix)]
        {
            let mut state = OWNER_INTERRUPTION_HANDLER_STATE
                .lock()
                .map_err(|error| CompositionError::InterruptionHandler(error.to_string()))?;
            if state.active_guards == 0 {
                OWNER_INTERRUPTION_SIGNAL.store(0, Ordering::SeqCst);
                for signal in [libc::SIGINT, libc::SIGTERM] {
                    let mut action: libc::sigaction = unsafe { std::mem::zeroed() };
                    action.sa_sigaction = record_owner_interruption_signal as *const () as usize;
                    action.sa_flags = 0;
                    unsafe {
                        libc::sigemptyset(&mut action.sa_mask);
                    }
                    let mut previous_action: libc::sigaction = unsafe { std::mem::zeroed() };
                    let result = unsafe { libc::sigaction(signal, &action, &mut previous_action) };
                    if result != 0 {
                        for (installed_signal, installed_action) in state.previous_actions.drain(..)
                        {
                            unsafe {
                                libc::sigaction(
                                    installed_signal,
                                    &installed_action,
                                    std::ptr::null_mut(),
                                );
                            }
                        }
                        return Err(CompositionError::InterruptionHandler(
                            std::io::Error::last_os_error().to_string(),
                        ));
                    }
                    state.previous_actions.push((signal, previous_action));
                }
            }
            state.active_guards += 1;
        }
        Ok(Self)
    }

    pub fn signal(&self) -> Option<i32> {
        owner_interruption_signal()
    }

    pub fn received_signal() -> Option<i32> {
        owner_interruption_signal()
    }
}

impl Drop for OwnerInterruptionGuard {
    fn drop(&mut self) {
        #[cfg(unix)]
        if let Ok(mut state) = OWNER_INTERRUPTION_HANDLER_STATE.lock()
            && state.active_guards > 0
        {
            state.active_guards -= 1;
            if state.active_guards == 0 {
                for (signal, previous_action) in state.previous_actions.drain(..) {
                    unsafe {
                        libc::sigaction(signal, &previous_action, std::ptr::null_mut());
                    }
                }
                OWNER_INTERRUPTION_SIGNAL.store(0, Ordering::SeqCst);
            }
        }
    }
}

pub(crate) fn owner_interruption_signal() -> Option<i32> {
    let signal = OWNER_INTERRUPTION_SIGNAL.load(Ordering::SeqCst);
    (signal != 0).then_some(signal)
}

pub fn observe_composition_process_identity(
    process_id: u32,
) -> Result<CompositionProcessIdentity, String> {
    #[cfg(target_os = "linux")]
    {
        let stat = fs::read_to_string(format!("/proc/{process_id}/stat"))
            .map_err(|error| format!("read Linux process identity for {process_id}: {error}"))?;
        let member = parse_linux_process_stat(process_id, &stat)?;
        Ok(CompositionProcessIdentity {
            process_id,
            start_time_ticks: Some(member.start_time_ticks),
            process_group_id: Some(member.process_group_id),
            session_id: Some(member.session_id),
        })
    }
    #[cfg(all(unix, not(target_os = "linux")))]
    {
        let pid = process_id as libc::pid_t;
        let process_group_id = unsafe { libc::getpgid(pid) };
        let session_id = unsafe { libc::getsid(pid) };
        if process_group_id < 0 || session_id < 0 {
            return Err(format!(
                "observe Unix process group/session for {process_id}: {}",
                std::io::Error::last_os_error()
            ));
        }
        Ok(CompositionProcessIdentity {
            process_id,
            start_time_ticks: None,
            process_group_id: Some(process_group_id as u32),
            session_id: Some(session_id as u32),
        })
    }
    #[cfg(windows)]
    {
        Ok(CompositionProcessIdentity {
            process_id,
            start_time_ticks: None,
            process_group_id: None,
            session_id: None,
        })
    }
}

pub fn current_composition_process_identity() -> Result<CompositionProcessIdentity, String> {
    observe_composition_process_identity(std::process::id())
}

pub fn initialize_composition_supervisor_backend() -> Result<CompositionSupervisorBackend, String> {
    #[cfg(target_os = "linux")]
    {
        let set_result = unsafe { libc::prctl(libc::PR_SET_CHILD_SUBREAPER, 1, 0, 0, 0) };
        if set_result != 0 {
            return Err(format!(
                "enable process-local Linux child subreaper: {}",
                std::io::Error::last_os_error()
            ));
        }
        if !linux_child_subreaper_is_active() {
            return Err("Linux child subreaper state could not be verified".into());
        }
        Ok(CompositionSupervisorBackend::LinuxSubreaper)
    }
    #[cfg(all(unix, not(target_os = "linux")))]
    {
        Ok(CompositionSupervisorBackend::UnixProcessGroup)
    }
    #[cfg(windows)]
    {
        Ok(CompositionSupervisorBackend::WindowsProcessGroup)
    }
}

fn linux_child_subreaper_is_active() -> bool {
    #[cfg(target_os = "linux")]
    {
        let mut enabled: libc::c_int = 0;
        let result = unsafe {
            libc::prctl(
                libc::PR_GET_CHILD_SUBREAPER,
                &mut enabled as *mut libc::c_int,
                0,
                0,
                0,
            )
        };
        result == 0 && enabled == 1
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}

pub fn composition_linux_boot_id() -> Result<Option<String>, String> {
    #[cfg(target_os = "linux")]
    {
        let value = fs::read_to_string("/proc/sys/kernel/random/boot_id")
            .map_err(|error| format!("read Linux boot identity: {error}"))?;
        let value = value.trim();
        if value.is_empty() || value.len() > 64 {
            return Err("Linux boot identity is empty or malformed".into());
        }
        Ok(Some(value.to_owned()))
    }
    #[cfg(not(target_os = "linux"))]
    {
        Ok(None)
    }
}

pub fn reap_composition_supervisor_descendants() -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        reap_linux_composition_descendants()
    }
    #[cfg(not(target_os = "linux"))]
    {
        Ok(())
    }
}

#[cfg(target_os = "linux")]
fn reap_linux_composition_descendants() -> Result<(), String> {
    let own_pid = std::process::id();
    let deadline = Instant::now() + MAX_LINUX_COMPOSITION_DESCENDANT_REAP_DURATION;
    loop {
        if Instant::now() >= deadline {
            return Err("reap Linux composition descendants exceeded its total deadline".into());
        }
        let mut status = 0;
        let result = unsafe { libc::waitpid(-1, &mut status, libc::WNOHANG) };
        if result > 0 {
            continue;
        }
        if result < 0 {
            let error = std::io::Error::last_os_error();
            if error.raw_os_error() == Some(libc::ECHILD) {
                return Ok(());
            }
            return Err(format!("reap Linux composition child: {error}"));
        }

        if Instant::now() >= deadline {
            return Err("reap Linux composition descendants exceeded its total deadline".into());
        }
        let children = linux_direct_children(own_pid, deadline)?;
        if Instant::now() >= deadline {
            return Err("reap Linux composition descendants exceeded its total deadline".into());
        }
        if children.is_empty() {
            return Err("waitpid reported a child but /proc lists no owned child".into());
        }
        for child in children {
            if Instant::now() >= deadline {
                return Err(
                    "reap Linux composition descendants exceeded its total deadline".into(),
                );
            }
            let current = observe_composition_process_identity(child.process_id)?;
            if Instant::now() >= deadline {
                return Err(
                    "reap Linux composition descendants exceeded its total deadline".into(),
                );
            }
            if current != child {
                return Err(format!(
                    "owned Linux child {} changed identity before termination",
                    child.process_id
                ));
            }
            let killed = unsafe { libc::kill(child.process_id as libc::pid_t, libc::SIGKILL) };
            if killed != 0 {
                let error = std::io::Error::last_os_error();
                if error.raw_os_error() != Some(libc::ESRCH) {
                    return Err(format!(
                        "terminate owned Linux child {}: {error}",
                        child.process_id
                    ));
                }
            }
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err("reap Linux composition descendants exceeded its total deadline".into());
        }
        std::thread::sleep(Duration::from_millis(10).min(remaining));
    }
}

#[cfg(target_os = "linux")]
fn linux_direct_children(
    parent_process_id: u32,
    deadline: Instant,
) -> Result<Vec<CompositionProcessIdentity>, String> {
    let entries = fs::read_dir("/proc")
        .map_err(|error| format!("enumerate Linux processes for child ownership: {error}"))?;
    let mut children = Vec::new();
    for entry in entries {
        if Instant::now() >= deadline {
            return Err(
                "enumerate Linux composition children exceeded the reaping deadline".into(),
            );
        }
        let entry = entry.map_err(|error| format!("enumerate Linux processes: {error}"))?;
        let Some(process_id) = entry
            .file_name()
            .to_str()
            .and_then(|name| name.parse::<u32>().ok())
        else {
            continue;
        };
        let stat_path = entry.path().join("stat");
        let stat = match fs::read_to_string(&stat_path) {
            Ok(stat) => stat,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => {
                return Err(format!(
                    "read Linux process stat {} while proving child ownership: {error}",
                    stat_path.display()
                ));
            }
        };
        if parse_linux_process_parent_id(process_id, &stat)? == parent_process_id {
            let member = parse_linux_process_stat(process_id, &stat)?;
            children.push(CompositionProcessIdentity {
                process_id,
                start_time_ticks: Some(member.start_time_ticks),
                process_group_id: Some(member.process_group_id),
                session_id: Some(member.session_id),
            });
        }
    }
    Ok(children)
}

#[path = "composition/model.rs"]
mod model;
pub use model::*;

#[path = "composition/runner.rs"]
mod runner;
pub use runner::*;

#[path = "composition/recovery_policy.rs"]
mod recovery_policy;
pub use recovery_policy::*;
pub use recovery_policy::{DeferredPredecessorProofError, DeferredRetryRefusal};

#[cfg(test)]
std::thread_local! {
    static EXECUTION_DIGEST_ENCODING_WORK: std::cell::Cell<(usize, usize)> =
        const { std::cell::Cell::new((0, 0)) };
}

#[path = "composition/recovery_execution.rs"]
mod recovery_execution;
pub use recovery_execution::*;

#[path = "composition/process_observation.rs"]
mod process_observation;
use process_observation::*;

#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
#[path = "composition/worktree_query_execution_tests.rs"]
mod worktree_query_execution_tests;

#[cfg(all(test, unix))]
#[path = "composition/macos_lsof_output_tests.rs"]
mod macos_lsof_output_tests;

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    #[link_name = "CompareStringOrdinal"]
    fn compare_string_ordinal(
        left: *const u16,
        left_count: i32,
        right: *const u16,
        right_count: i32,
        ignore_case: i32,
    ) -> i32;
}

#[path = "composition/node_dispatch.rs"]
mod node_dispatch;
use node_dispatch::*;

#[path = "composition/source_identity.rs"]
mod source_identity;
use source_identity::*;

#[path = "composition/attempt_store.rs"]
mod attempt_store;
pub use attempt_store::*;

#[cfg(test)]
#[path = "composition/composition_execution_digest_tests.rs"]
mod composition_execution_digest_tests;

#[cfg(test)]
#[path = "composition/composition_outcome_adapter_tests.rs"]
mod composition_outcome_adapter_tests;

#[cfg(test)]
#[path = "composition/composition_parent_tests.rs"]
mod composition_parent_tests;

#[cfg(all(test, target_os = "linux"))]
#[path = "composition/linux_process_group_reconciliation_tests.rs"]
mod linux_process_group_reconciliation_tests;

#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
#[path = "composition/native_composition_fixtures.rs"]
mod native_composition_fixtures;

#[cfg(all(test, target_os = "macos"))]
#[path = "composition/macos_observation_path_tests.rs"]
mod macos_observation_path_tests;

#[cfg(all(test, target_os = "linux"))]
#[path = "composition/external_observer_deferred_tests.rs"]
mod external_observer_deferred_tests;

#[cfg(all(test, target_os = "linux"))]
#[path = "composition/verifier_process_observation_tests.rs"]
mod verifier_process_observation_tests;

#[path = "composition/worktree.rs"]
mod worktree;
use worktree::*;

#[cfg(all(
    test,
    any(
        target_os = "linux",
        target_os = "macos",
        target_os = "ios",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly"
    )
))]
#[path = "composition/read_set_containment_tests.rs"]
mod read_set_containment_tests;

#[cfg(all(test, windows))]
#[path = "composition/path_containment_tests.rs"]
mod path_containment_tests;

#[cfg(test)]
#[path = "composition/rustup_default_host_settings_tests.rs"]
mod rustup_default_host_settings_tests;
