use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ReportedCleanupPhase {
    Deadline,
    WaitChildren,
    EnumerateProc,
    ScanProc,
    ReadProcEntry,
    ReadProcStat,
    ProcEntryRace,
    VerifyChildIdentity,
    SignalChild,
    ParentForcedSupervisorTermination,
    ObserverFailureCleanup,
    ParentWaitError,
    DecodeInitialOutcome,
    DecodeOutcome,
    SupervisorErrorMessage,
    UnexpectedSupervisorMessage,
    SupervisorOutcomeChannel,
    MessageTransportSetup,
    RequestChannel,
    StartupMessageChannel,
    StartupHandshake,
    StartupErrorCleanup,
    OwnerRetainedPendingCleanup,
    MacOriginalGroupSignal,
    MacDirectChildReapUnconfirmed,
    FallbackExecutorObservationUnconfirmed,
    FallbackDirectChildReapUnconfirmed,
    FallbackDescendantCleanupUnconfirmed,
    FallbackCapturePipeOwnerUnknown,
    ChildIdentityUnconfirmed,
    DirectChildReapUnconfirmed,
    MacCapturePipeOwnerUnknown,
    Unknown,
}

impl ReportedCleanupPhase {
    pub(in crate::workspace_package_runner) fn from_recorded_phase(phase: &str) -> Self {
        if phase == "verification supervisor returned an invalid start identity" {
            return Self::StartupHandshake;
        }
        serde_json::from_value(serde_json::Value::String(phase.to_owned())).unwrap_or(Self::Unknown)
    }
}

pub(in crate::workspace_package_runner) fn cleanup_diagnostic(
    uncertainty: &cockpit_verification::CleanupUncertainty,
    record: &cockpit_verification::VerificationExecutionRecord,
) -> serde_json::Value {
    let phases = uncertainty
        .phase
        .split(';')
        .take(16)
        .map(ReportedCleanupPhase::from_recorded_phase)
        .collect::<Vec<_>>();
    let reasons = uncertainty
        .reason
        .split(';')
        .take(16)
        .map(cleanup_reason)
        .collect::<Vec<_>>();
    serde_json::json!({
        "phases": phases,
        "phasesTruncated": uncertainty.phase.split(';').count() > 16,
        "reasons": reasons,
        "reasonsTruncated": uncertainty.reason.split(';').count() > 16,
        "remainingPids": uncertainty.remaining_pids.iter().take(128).copied().collect::<Vec<_>>(),
        "remainingPidsTruncated": uncertainty.remaining_pids_truncated || uncertainty.remaining_pids.len() > 128,
        "spawned": record.spawned,
        "processExitCode": record.exit_code,
        "terminationSignal": record.termination_signal,
        "timedOut": record.timed_out,
        "elapsedMs": record.elapsed_ms,
        "captureComplete": record.task_output_capture.as_ref().map(|capture| capture.complete),
    })
}

fn cleanup_reason(reason: &str) -> serde_json::Value {
    let reason_code = match reason {
        "verification supervisor child reap exceeded its cleanup deadline" => "child_reap_deadline",
        "verification /proc scan exceeded cleanup deadline" => "proc_scan_deadline",
        "verification /proc entry count exceeds its bound" => "proc_entry_count_bound",
        "verification cleanup /proc entry budget exceeded" => "proc_entry_budget",
        "verification /proc stat bytes exceed their bound" => "proc_stat_bytes_bound",
        "verification cleanup /proc byte budget exceeded" => "proc_byte_budget",
        "verification direct child count exceeds its bound" => "direct_child_count_bound",
        "supervisor did not finish after its initial outcome" => "initial_outcome_cleanup_deadline",
        "supervisor did not stop after the bounded parent-close grace"
        | "supervisor did not stop within the bounded parent-close grace" => "parent_close_grace",
        "verification supervisor did not exit within its cleanup deadline" => {
            "supervisor_exit_deadline"
        }
        "verification supervisor message channel is unavailable" => "message_channel_unavailable",
        "verification supervisor returned an unexpected message" => "unexpected_message",
        "verification supervisor closed before a complete outcome"
        | "verification supervisor closed before its outcome" => "closed_before_outcome",
        "verification supervisor emitted data after its terminal message" => "data_after_terminal",
        "verification supervisor emitted duplicate Started" => "duplicate_started",
        "verification supervisor omitted Started for a spawned command" => "missing_started",
        "verification supervisor messages exceed the byte limit or are unterminated" => {
            "message_bound_or_unterminated"
        }
        "verification supervisor outcome exceeds its byte limit" => "outcome_byte_bound",
        "verification supervisor outcome contradicts its spawn/cleanup/exit/timeout state" => {
            "invalid_outcome_state"
        }

        "verification supervisor returned an invalid start identity" => "invalid_start_identity",
        "read verification supervisor outcome: timed out waiting on channel" => {
            "outcome_channel_timeout"
        }
        "read verification supervisor outcome: channel is empty and sending half is closed" => {
            "outcome_channel_disconnected"
        }
        _ if reason.starts_with("read verification supervisor message: ") => "message_read_failed",
        _ if reason.starts_with("decode verification supervisor message: ") => {
            "message_decode_failed"
        }
        _ if reason.starts_with("poll verification supervisor message pipe: ") => {
            "message_pipe_poll_failed"
        }
        _ if reason.starts_with("decode verification supervisor outcome: ") => {
            "outcome_decode_failed"
        }
        _ if reason.starts_with("encode verification supervisor outcome: ") => {
            "outcome_encode_failed"
        }
        _ if reason.starts_with("write verification supervisor outcome: ") => {
            "outcome_write_failed"
        }
        _ if reason.starts_with("wait for owned verification child: ") => "child_wait_failed",
        _ if reason.starts_with("/proc/")
            && reason.ends_with("/stat disappeared during bounded scan") =>
        {
            "proc_entry_disappeared"
        }
        _ if reason.starts_with("verify owned verification descendant ")
            && reason.contains("owned verification child changed parent from ") =>
        {
            "child_parent_changed"
        }
        _ => "other",
    };
    let os_error = reason
        .rsplit_once(" (os error ")
        .and_then(|(_, code)| code.strip_suffix(')'))
        .and_then(|code| code.parse::<i32>().ok())
        .filter(|code| *code > 0);
    serde_json::json!({"code": reason_code, "osError": os_error})
}
