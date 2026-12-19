use super::*;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct ExecutionOutcome {
    pub(super) spawned: bool,
    pub(super) passed: bool,
    pub(super) exit_code: Option<i32>,
    pub(super) termination_signal: Option<i32>,
    pub(super) stdout: Vec<u8>,
    pub(super) stderr: Vec<u8>,
    pub(super) stdout_truncated: bool,
    pub(super) stderr_truncated: bool,
    pub(super) output_digest: Option<String>,
    pub(super) output_truncated: bool,
    pub(super) timed_out: bool,
    pub(super) elapsed_ms: u128,
    pub(super) timeout_seconds: u64,
    pub(super) deadline_ms: u128,
    pub(super) cleanup_uncertain: Option<CleanupUncertainty>,
    pub(super) task_output_capture: Option<TaskOutputCaptureRecord>,
}

pub(super) fn observed_command_result(outcome: &ExecutionOutcome) -> ObservedCommandResult {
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

pub(crate) const FALLBACK_DESCENDANT_CLEANUP_UNCONFIRMED: &str =
    "fallback_descendant_cleanup_unconfirmed";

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
pub(super) struct VerificationSupervisorOutcomeWire {
    pub(super) spawned: bool,
    pub(super) passed: bool,
    pub(super) exit_code: Option<i32>,
    pub(super) termination_signal: Option<i32>,
    pub(super) stdout: Vec<u8>,
    pub(super) stderr: Vec<u8>,
    pub(super) stdout_truncated: bool,
    pub(super) stderr_truncated: bool,
    pub(super) output_digest: Option<String>,
    pub(super) output_truncated: bool,
    pub(super) timed_out: bool,
    pub(super) elapsed_ms: String,
    pub(super) timeout_seconds: u64,
    pub(super) deadline_ms: String,
    pub(super) cleanup_uncertain: Option<CleanupUncertainty>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) task_output_capture: Option<TaskOutputCaptureRecord>,
}

impl VerificationSupervisorOutcomeWire {
    #[cfg(unix)]
    pub(super) fn owner_retained(&self) -> bool {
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

pub(super) fn parse_supervisor_u128(field: &str, value: &str) -> Result<u128, String> {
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
pub(super) struct VerificationSupervisorRequest {
    pub(super) schema_version: u32,
    pub(super) command_id: String,
    pub(super) program: String,
    pub(super) args: Vec<String>,
    pub(super) current_dir: Option<SupervisorOsString>,
    pub(super) environment: Vec<(SupervisorOsString, SupervisorOsString)>,
    pub(super) clear_environment: bool,
    pub(super) timeout_seconds: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) precise_timeout: Option<Duration>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) private_input: Option<PrivateSupervisorInput>,
    #[serde(default)]
    pub(super) cleanup_context: Option<SupervisorCleanupContext>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) task_output_capture: Option<SupervisorTaskOutputCapture>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub(super) struct SupervisorOsString(pub(super) Vec<u32>);

impl SupervisorOsString {
    pub(super) fn from_os(value: &std::ffi::OsStr) -> Self {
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

    pub(super) fn into_os(self) -> Result<std::ffi::OsString, String> {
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
    pub(super) fn from_command(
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
            private_input: command.private_input.clone(),
            cleanup_context,
            task_output_capture,
        }
    }

    pub(super) fn to_command(&self) -> Result<VerificationCommand, String> {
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
        if let Some(input) = &self.private_input {
            command = command.with_private_supervised_input(input.clone().into_bytes())?;
        }
        Ok(command)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "messageType", rename_all = "camelCase", deny_unknown_fields)]
pub(super) enum VerificationSupervisorMessage {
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
pub(super) type VerificationSupervisorReader = ();

#[cfg(not(unix))]
pub(super) type VerificationSupervisorReader = std::thread::JoinHandle<()>;

pub(super) enum VerificationSupervisorMessages {
    #[cfg(any(test, not(unix)))]
    Channel(mpsc::Receiver<Result<VerificationSupervisorMessage, String>>),
    #[cfg(unix)]
    Pipe(std::cell::RefCell<UnixSupervisorMessagePipe>),
}

impl VerificationSupervisorMessages {
    #[cfg(any(test, not(unix)))]
    pub(super) fn from_channel(
        receiver: mpsc::Receiver<Result<VerificationSupervisorMessage, String>>,
    ) -> Self {
        Self::Channel(receiver)
    }

    pub(super) fn recv_timeout(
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
    pub(super) fn pump(&self) -> Result<(), String> {
        match self {
            #[cfg(any(test, not(unix)))]
            Self::Channel(_) => Ok(()),
            #[cfg(unix)]
            Self::Pipe(pipe) => pipe.borrow_mut().pump(),
        }
    }

    #[cfg(unix)]
    pub(super) fn terminal_seen(&self) -> bool {
        match self {
            #[cfg(any(test, not(unix)))]
            Self::Channel(_) => false,
            #[cfg(unix)]
            Self::Pipe(pipe) => pipe.borrow().terminal,
        }
    }

    #[cfg(unix)]
    pub(super) fn owner_retained(&self) -> bool {
        match self {
            #[cfg(any(test, not(unix)))]
            Self::Channel(_) => false,
            Self::Pipe(pipe) => pipe.borrow().pending.iter().any(|message| {
                matches!(message, VerificationSupervisorMessage::Outcome { outcome } if outcome.owner_retained())
            }),
        }
    }

    #[cfg(unix)]
    pub(super) fn completed_naturally(&self) -> bool {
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
pub(super) struct UnixSupervisorMessagePipe {
    pub(super) reader: supervisor_pipe::FrameReader<std::process::ChildStderr>,
    pub(super) pending: VecDeque<VerificationSupervisorMessage>,
    pub(super) started: bool,
    pub(super) terminal: bool,
    pub(super) eof: bool,
    pub(super) failure: Option<String>,
}

#[cfg(unix)]
impl UnixSupervisorMessagePipe {
    pub(super) fn new(stream: std::process::ChildStderr) -> Result<Self, String> {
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

    pub(super) fn fail(&mut self, reason: String) -> Result<(), String> {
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

    pub(super) fn pump(&mut self) -> Result<(), String> {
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

    pub(super) fn receive_until(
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

pub(super) fn supervisor_message_transport(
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

pub(super) const CLEANUP_UNCERTAIN_LAUNCH_PREFIX: &str = "__verification_cleanup_uncertain__:";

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
    {
        use crate::workspace_trace::fixed_worker::{Trace, span};
        let trace = Trace::from_stdout();
        return span(trace.as_ref(), 1, || {
            run_verification_supervisor_inner(trace.clone())
        });
    }
    #[cfg(not(target_os = "linux"))]
    run_verification_supervisor_inner()
}

fn run_verification_supervisor_inner(
    #[cfg(target_os = "linux")] mut trace: Option<crate::workspace_trace::fixed_worker::Trace>,
) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    use crate::workspace_trace::fixed_worker::span;
    #[cfg(target_os = "linux")]
    span(trace.as_ref(), 2, initialize_composition_supervisor_backend)?;

    #[cfg(target_os = "linux")]
    if let Some(t) = &trace {
        t.event(3, None);
    }
    let request_bytes = {
        let stdin = std::io::stdin();
        let input = stdin.lock();
        let mut bytes = Vec::new();
        let count = input
            .take((MAX_SUPERVISOR_REQUEST_BYTES + 1) as u64)
            .read_until(b'\n', &mut bytes)
            .map_err(|error| {
                #[cfg(target_os = "linux")]
                if let Some(t) = &trace {
                    t.event(3, Some("error"));
                }
                format!("read verification supervisor request: {error}")
            })?;
        if count == 0 || bytes.len() > MAX_SUPERVISOR_REQUEST_BYTES || bytes.last() != Some(&b'\n')
        {
            #[cfg(target_os = "linux")]
            if let Some(t) = &trace {
                t.event(3, Some("error"));
            }
            let message = "verification supervisor request is empty, oversized, or unterminated";
            write_supervisor_start_message(None, Some(message))?;
            return Err(message.into());
        }
        bytes.pop();
        bytes
    };
    #[cfg(target_os = "linux")]
    if let Some(t) = &trace {
        t.event(3, Some("ok"));
        t.event(4, None);
    }
    let request: VerificationSupervisorRequest = match serde_json::from_slice(&request_bytes) {
        Ok(request) => request,
        Err(error) => {
            #[cfg(target_os = "linux")]
            if let Some(t) = &trace {
                t.event(4, Some("error"));
            }
            let message = format!("decode verification supervisor request: {error}");
            write_supervisor_start_message(None, Some(&message))?;
            return Err(message);
        }
    };
    #[cfg(target_os = "linux")]
    {
        if let Some(t) = &trace {
            let bound = t.matches(&request.command_id);
            t.event(4, Some(if bound { "ok" } else { "unbound" }));
            if !bound {
                trace = None;
            }
        }
        if let Some(t) = &trace {
            t.event(5, None);
        }
    }
    let command = match request.to_command() {
        Ok(command) => command,
        Err(error) => {
            #[cfg(target_os = "linux")]
            if let Some(t) = &trace {
                t.event(5, Some("error"));
            }
            write_supervisor_start_message(None, Some(&error))?;
            return Err(error);
        }
    };

    #[cfg(target_os = "linux")]
    if let Some(t) = &trace {
        t.event(5, Some("ok"));
        t.event(6, None);
    }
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
            #[cfg(target_os = "linux")]
            if let Some(t) = &trace {
                t.event(6, Some("error"));
            }
            let message = format!("start verification parent watcher: {error}");
            let _ = write_supervisor_start_message(None, Some(&message));
            message
        })?;
    drop(watcher);
    #[cfg(target_os = "linux")]
    if let Some(t) = &trace {
        t.event(6, Some("ok"));
    }

    let mut announce_started = |process_id| {
        #[cfg(target_os = "linux")]
        return span(trace.as_ref(), 21, || {
            write_supervisor_start_message(Some(process_id), None)
        });
        #[cfg(not(target_os = "linux"))]
        return write_supervisor_start_message(Some(process_id), None);
    };
    #[cfg(target_os = "macos")]
    let mut retained_child: Option<Child> = None;
    let outcome = execute_captured_inner(
        &command,
        None,
        None,
        Some(&cancelled),
        Some(&mut announce_started),
        request.task_output_capture.as_ref(),
        #[cfg(target_os = "linux")]
        trace.as_ref(),
        ExecutionCleanupScope {
            #[cfg(target_os = "macos")]
            retained_child: request
                .cleanup_context
                .as_ref()
                .map(|_| &mut retained_child),
            #[cfg(not(target_os = "macos"))]
            retained_child: None,
            managed_linux_cleanup: cfg!(target_os = "linux"),
        },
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
        if let Err(uncertainty) = span(trace.as_ref(), 16, reap_verification_supervisor_children) {
            outcome.exit_code = None;
            apply_cleanup_uncertainty(&mut outcome, uncertainty);
        }
        outcome
    };

    #[cfg(target_os = "linux")]
    if let Some(t) = &trace {
        t.event(17, None);
    }
    let response = serde_json::to_vec(&VerificationSupervisorMessage::Outcome {
        outcome: Box::new(outcome.into()),
    })
    .map_err(|error| {
        #[cfg(target_os = "linux")]
        if let Some(t) = &trace {
            t.event(17, Some("error"));
        }
        format!("encode verification supervisor outcome: {error}")
    })?;
    if response.len() + 1 > MAX_SUPERVISOR_RESPONSE_BYTES {
        #[cfg(target_os = "linux")]
        if let Some(t) = &trace {
            t.event(17, Some("error"));
        }
        return Err("verification supervisor outcome exceeds its byte limit".into());
    }
    #[cfg(target_os = "linux")]
    if let Some(t) = &trace {
        t.event(17, Some("ok"));
    }
    let mut stderr = std::io::stderr().lock();
    #[cfg(target_os = "linux")]
    span(trace.as_ref(), 18, || {
        write_supervisor_outcome_message(&response, &mut stderr)
    })?;
    #[cfg(not(target_os = "linux"))]
    write_supervisor_outcome_message(&response, &mut stderr)?;
    #[cfg(target_os = "macos")]
    if let (Some(context), Some(mut child)) = (request.cleanup_context.as_ref(), retained_child) {
        serve_cleanup_mailbox(context, &command.id, &mut child);
    }
    Ok(())
}
