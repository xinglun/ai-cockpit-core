use cockpit_git::GitRepository;
use cockpit_protocol::{
    AgentInterfaceManifest, AgentProvider, OutcomeDelivery, OutcomeDeliverySegment,
    RepositoryConfig, validate_agent_interface_version, validate_protocol_version,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use sha2::{Digest as ShaDigest, Sha256};
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;
use tempfile::NamedTempFile;
use thiserror::Error;

pub mod gitlab_observation;
mod outcome_dispatch_journal;
mod outcome_host_io;
pub use outcome_host_io::{
    BoundedProbeError, BoundedProbeFailureKind, DirectProbeChild, run_bounded_prepared_input,
    run_bounded_prepared_input_until, run_bounded_probe, run_bounded_probe_until,
};
mod outcome_host_io_rule;
mod outcome_receipt_route_rule;

const MAX_AGENT_METADATA_BYTES: u64 = 1024 * 1024;
const ADAPTER_BEGIN_MARKER: &str = "<!-- AI_COCKPIT_ADAPTER_BEGIN";
const ADAPTER_END_MARKER: &str = "<!-- AI_COCKPIT_ADAPTER_END -->";
const AGENT_FIRST_START_DOCUMENT: &str =
    include_str!("../../../docs/reference/agent-first-start.md");

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentRepositoryContext {
    pub root: PathBuf,
    pub manifest_path: PathBuf,
    pub repository_id: String,
    pub manifest: AgentInterfaceManifest,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DetectionResult {
    pub provider: AgentProvider,
    pub target: PathBuf,
    pub state: String,
    pub current_digest: Option<String>,
    pub conflict: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AdapterPlan {
    pub provider: AgentProvider,
    pub target: PathBuf,
    pub repository_id: String,
    pub current_digest: Option<String>,
    pub conflict: Option<String>,
    pub executable: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AdapterReceipt {
    pub provider: AgentProvider,
    pub target: PathBuf,
    pub ownership_path: PathBuf,
    pub repository_id: String,
    pub installed_digest: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgentState {
    Unattached,
    Attached,
    DiscoveryAvailable,
    AdapterInstalled,
    Connected,
    Verified,
    Degraded,
    Conflict,
}

impl AgentState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unattached => "UNATTACHED",
            Self::Attached => "ATTACHED",
            Self::DiscoveryAvailable => "DISCOVERY_AVAILABLE",
            Self::AdapterInstalled => "ADAPTER_INSTALLED",
            Self::Connected => "CONNECTED",
            Self::Verified => "VERIFIED",
            Self::Degraded => "DEGRADED",
            Self::Conflict => "CONFLICT",
        }
    }

    pub fn exit_code(self) -> AgentExitCode {
        match self {
            Self::Verified | Self::Connected => AgentExitCode::Ready,
            Self::Degraded | Self::Attached | Self::DiscoveryAvailable | Self::AdapterInstalled => {
                AgentExitCode::Degraded
            }
            Self::Unattached => AgentExitCode::ConfigurationError,
            Self::Conflict => AgentExitCode::InterventionRequired,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgentExitCode {
    Ready = 0,
    Degraded = 1,
    ConfigurationError = 2,
    InterventionRequired = 3,
    IncompatibleProtocol = 4,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HostDeliveryCapabilities {
    pub acceptance_confirmation: bool,
    pub display_confirmation: bool,
    pub idempotency: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutcomeMessageReceipt {
    pub delivery_id: cockpit_core::Digest,
    pub part: u32,
    pub segment_digest: cockpit_core::Digest,
    pub accepted: Option<bool>,
    pub displayed: Option<bool>,
}

impl OutcomeMessageReceipt {
    pub fn for_segment(
        segment: &OutcomeDeliverySegment,
        accepted: Option<bool>,
        displayed: Option<bool>,
    ) -> Self {
        Self {
            delivery_id: segment.delivery_id.clone(),
            part: segment.part,
            segment_digest: segment.body_digest.clone(),
            accepted,
            displayed,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutcomeAssistantMessageEvent {
    pub schema_version: u32,
    pub event: String,
    pub segment: OutcomeDeliverySegment,
}

impl OutcomeAssistantMessageEvent {
    pub fn from_segment(segment: &OutcomeDeliverySegment) -> Self {
        Self {
            schema_version: 1,
            event: "assistant_message".into(),
            segment: segment.clone(),
        }
    }
}

pub fn assistant_message_events(delivery: &OutcomeDelivery) -> Vec<OutcomeAssistantMessageEvent> {
    delivery
        .segments
        .iter()
        .map(OutcomeAssistantMessageEvent::from_segment)
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutcomeDeliveryProgress {
    pub schema_version: u32,
    pub delivery_id: cockpit_core::Digest,
    pub work_item_id: String,
    pub archive_identity: cockpit_core::Digest,
    pub language: String,
    pub confirmed: Vec<OutcomeMessageReceipt>,
}

impl OutcomeDeliveryProgress {
    pub fn new(delivery: &OutcomeDelivery) -> Self {
        Self {
            schema_version: 1,
            delivery_id: delivery.delivery_id.clone(),
            work_item_id: delivery.work_item_id.clone(),
            archive_identity: delivery.archive_identity.clone(),
            language: delivery.language.clone(),
            confirmed: Vec::new(),
        }
    }

    fn validate_for(&self, delivery: &OutcomeDelivery) -> Result<(), AgentError> {
        if self.schema_version != 1
            || self.delivery_id != delivery.delivery_id
            || self.work_item_id != delivery.work_item_id
            || self.archive_identity != delivery.archive_identity
            || self.language != delivery.language
        {
            return Err(AgentError::State {
                path: PathBuf::from("<outcome-delivery-progress>"),
                message: "delivery progress identity is stale or mismatched".into(),
            });
        }
        for (expected, receipt) in (1..).zip(&self.confirmed) {
            let Some(segment) = delivery
                .segments
                .get(receipt.part.saturating_sub(1) as usize)
            else {
                return Err(AgentError::State {
                    path: PathBuf::from("<outcome-delivery-progress>"),
                    message: "delivery progress references an unknown segment".into(),
                });
            };
            if receipt.part != expected
                || receipt.delivery_id != delivery.delivery_id
                || receipt.segment_digest != segment.body_digest
                || receipt.accepted != Some(true)
            {
                return Err(AgentError::State {
                    path: PathBuf::from("<outcome-delivery-progress>"),
                    message: "delivery progress is not a contiguous accepted receipt chain".into(),
                });
            }
        }
        Ok(())
    }

    fn record(
        &mut self,
        delivery: &OutcomeDelivery,
        segment: &OutcomeDeliverySegment,
        receipt: OutcomeMessageReceipt,
    ) -> Result<(), AgentError> {
        if receipt.accepted != Some(true) {
            return Ok(());
        }
        if receipt.delivery_id != delivery.delivery_id
            || receipt.part != segment.part
            || receipt.segment_digest != segment.body_digest
        {
            return Err(AgentError::State {
                path: PathBuf::from("<outcome-delivery-progress>"),
                message: "host receipt does not match the sent Outcome segment".into(),
            });
        }
        self.confirmed.push(receipt);
        self.validate_for(delivery)
    }
}

pub trait OutcomeMessageHost {
    fn capabilities(&self) -> HostDeliveryCapabilities;
    fn send_message(
        &mut self,
        message: &OutcomeDeliverySegment,
    ) -> Result<OutcomeMessageReceipt, AgentError>;

    fn reconcile_message(
        &self,
        _message: &OutcomeDeliverySegment,
    ) -> Result<Option<OutcomeMessageReceipt>, AgentError> {
        Ok(None)
    }
}

#[derive(Default)]
pub struct ReturnOnlyOutcomeHost {
    returned_segments: Vec<OutcomeDeliverySegment>,
}

impl ReturnOnlyOutcomeHost {
    pub fn returned_segment_count(&self) -> usize {
        self.returned_segments.len()
    }
}

impl OutcomeMessageHost for ReturnOnlyOutcomeHost {
    fn capabilities(&self) -> HostDeliveryCapabilities {
        HostDeliveryCapabilities::default()
    }

    fn send_message(
        &mut self,
        message: &OutcomeDeliverySegment,
    ) -> Result<OutcomeMessageReceipt, AgentError> {
        self.returned_segments.push(message.clone());
        Ok(OutcomeMessageReceipt::for_segment(message, None, None))
    }
}

pub struct CommandOutcomeMessageHost {
    program: PathBuf,
    args: Vec<OsString>,
    capabilities: HostDeliveryCapabilities,
    timeout: Duration,
}

impl CommandOutcomeMessageHost {
    pub const ENV_PROGRAM: &'static str = "AI_COCKPIT_OUTCOME_HOST_PROGRAM";
    const MAX_RECEIPT_BYTES: usize = 64 * 1024;
    const MAX_ERROR_BYTES: usize = 4 * 1024;

    pub fn new(program: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
            args: Vec::new(),
            capabilities: HostDeliveryCapabilities::default(),
            timeout: Duration::from_secs(30),
        }
    }

    pub fn with_args(mut self, args: impl IntoIterator<Item = OsString>) -> Self {
        self.args = args.into_iter().collect();
        self
    }

    pub fn with_capabilities(mut self, capabilities: HostDeliveryCapabilities) -> Self {
        self.capabilities = capabilities;
        self
    }

    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    pub fn from_environment() -> Result<Option<Self>, AgentError> {
        let Some(program) = std::env::var_os(Self::ENV_PROGRAM) else {
            return Ok(None);
        };
        if program.is_empty() {
            return Err(AgentError::State {
                path: PathBuf::from(Self::ENV_PROGRAM),
                message: "host program path is empty".into(),
            });
        }
        Ok(Some(Self::new(program)))
    }

    fn bounded_text(bytes: &[u8], limit: usize) -> String {
        String::from_utf8_lossy(&bytes[..bytes.len().min(limit)]).into_owned()
    }

    fn resolved_args(&self, message: &OutcomeDeliverySegment) -> Vec<OsString> {
        let replacements = [
            ("{deliveryId}", message.delivery_id.to_string()),
            ("{workItemId}", message.work_item_id.clone()),
            ("{archiveIdentity}", message.archive_identity.to_string()),
            ("{language}", message.language.clone()),
            ("{part}", message.part.to_string()),
            ("{totalParts}", message.total_parts.to_string()),
            ("{segmentDigest}", message.body_digest.to_string()),
        ];
        self.args
            .iter()
            .map(|arg| {
                let mut value = arg.to_string_lossy().into_owned();
                for (needle, replacement) in &replacements {
                    value = value.replace(needle, replacement);
                }
                OsString::from(value)
            })
            .collect()
    }
}

impl OutcomeMessageHost for CommandOutcomeMessageHost {
    fn capabilities(&self) -> HostDeliveryCapabilities {
        self.capabilities
    }

    fn send_message(
        &mut self,
        message: &OutcomeDeliverySegment,
    ) -> Result<OutcomeMessageReceipt, AgentError> {
        let request = serde_json::to_vec(&OutcomeAssistantMessageEvent::from_segment(message))
            .map_err(|error| AgentError::State {
                path: self.program.clone(),
                message: format!("serialize host message: {error}"),
            })?;
        let mut command = Command::new(&self.program);
        command.args(self.resolved_args(message));
        let output = outcome_host_io::exchange(
            command,
            &request,
            self.timeout,
            Self::MAX_RECEIPT_BYTES,
            Self::MAX_ERROR_BYTES,
        )
        .map_err(|message| AgentError::State {
            path: self.program.clone(),
            message,
        })?;
        if !output.status.success() {
            return Err(AgentError::State {
                path: self.program.clone(),
                message: format!(
                    "host adapter exited with {}: {}",
                    output.status,
                    Self::bounded_text(&output.stderr, Self::MAX_ERROR_BYTES)
                ),
            });
        }
        serde_json::from_slice(&output.stdout).map_err(|error| AgentError::State {
            path: self.program.clone(),
            message: format!("invalid host adapter receipt: {error}"),
        })
    }
}

pub enum ConfiguredOutcomeMessageHost {
    ReturnOnly(ReturnOnlyOutcomeHost),
    Command(CommandOutcomeMessageHost),
}

impl ConfiguredOutcomeMessageHost {
    pub fn mode(&self) -> &'static str {
        match self {
            Self::ReturnOnly(_) => "full_handoff_only",
            Self::Command(_) => "external_command",
        }
    }

    pub fn is_return_only(&self) -> bool {
        matches!(self, Self::ReturnOnly(_))
    }

    pub fn returned_segment_count(&self) -> Option<usize> {
        match self {
            Self::ReturnOnly(host) => Some(host.returned_segment_count()),
            Self::Command(_) => None,
        }
    }
}

impl OutcomeMessageHost for ConfiguredOutcomeMessageHost {
    fn capabilities(&self) -> HostDeliveryCapabilities {
        match self {
            Self::ReturnOnly(host) => host.capabilities(),
            Self::Command(host) => host.capabilities(),
        }
    }

    fn send_message(
        &mut self,
        message: &OutcomeDeliverySegment,
    ) -> Result<OutcomeMessageReceipt, AgentError> {
        match self {
            Self::ReturnOnly(host) => host.send_message(message),
            Self::Command(host) => host.send_message(message),
        }
    }
}

pub fn configured_outcome_host() -> Result<ConfiguredOutcomeMessageHost, AgentError> {
    Ok(match CommandOutcomeMessageHost::from_environment()? {
        Some(host) => ConfiguredOutcomeMessageHost::Command(host),
        None => ConfiguredOutcomeMessageHost::ReturnOnly(ReturnOnlyOutcomeHost::default()),
    })
}

pub fn load_outcome_delivery_progress(
    path: &Path,
) -> Result<Option<OutcomeDeliveryProgress>, AgentError> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(source) => {
            return Err(AgentError::Read {
                path: path.to_path_buf(),
                source,
            });
        }
    };
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Err(AgentError::State {
            path: path.to_path_buf(),
            message: "delivery progress must be a regular file".into(),
        });
    }
    reject_symlink(path)?;
    let bytes = read_bounded_bytes(path)?;
    serde_json::from_slice(&bytes)
        .map(Some)
        .map_err(|error| AgentError::State {
            path: path.to_path_buf(),
            message: format!("invalid delivery progress: {error}"),
        })
}

pub fn persist_outcome_delivery_progress(
    path: &Path,
    progress: &OutcomeDeliveryProgress,
) -> Result<(), AgentError> {
    let parent = path.parent().ok_or_else(|| AgentError::State {
        path: path.to_path_buf(),
        message: "delivery progress path has no parent".into(),
    })?;
    fs::create_dir_all(parent).map_err(|source| AgentError::Read {
        path: parent.to_path_buf(),
        source,
    })?;
    let mut temporary = NamedTempFile::new_in(parent).map_err(|source| AgentError::Read {
        path: parent.to_path_buf(),
        source,
    })?;
    serde_json::to_writer_pretty(&mut temporary, progress).map_err(|error| AgentError::State {
        path: path.to_path_buf(),
        message: format!("serialize delivery progress: {error}"),
    })?;
    temporary
        .write_all(b"\n")
        .and_then(|_| temporary.flush())
        .map_err(|source| AgentError::Read {
            path: path.to_path_buf(),
            source,
        })?;
    temporary.persist(path).map_err(|error| AgentError::Read {
        path: path.to_path_buf(),
        source: error.error,
    })?;
    Ok(())
}

pub fn remove_outcome_delivery_progress(path: &Path) -> Result<(), AgentError> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => {
            if metadata.file_type().is_symlink() || !metadata.is_file() {
                return Err(AgentError::State {
                    path: path.to_path_buf(),
                    message: "delivery progress must be a regular file".into(),
                });
            }
            fs::remove_file(path).map_err(|source| AgentError::Read {
                path: path.to_path_buf(),
                source,
            })?;
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(source) => {
            return Err(AgentError::Read {
                path: path.to_path_buf(),
                source,
            });
        }
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutcomeDeliveryReport {
    pub delivery_id: String,
    pub work_item_id: String,
    pub sent_parts: usize,
    pub total_parts: usize,
    pub complete: bool,
    pub delivery_state: String,
    pub host_confirmation: String,
    pub duplicate_risk: bool,
    pub progress: OutcomeDeliveryProgress,
    pub next_action: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OutcomeDeliveryApplicationFailure {
    Interrupted {
        sent_parts: usize,
        progress: OutcomeDeliveryProgress,
        message: String,
    },
    HostAdapter {
        message: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutcomeDeliveryApplicationResult {
    pub delivery: OutcomeDelivery,
    pub report: Result<OutcomeDeliveryReport, OutcomeDeliveryApplicationFailure>,
    pub host_delivery_mode: String,
    pub host_display_confirmation: String,
    pub returned_segment_events: Option<usize>,
    pub handoff: String,
}

impl OutcomeDeliveryApplicationResult {
    pub fn delivery_report_json(&self) -> Result<Value, serde_json::Error> {
        match &self.report {
            Ok(report) => serde_json::to_value(report),
            Err(OutcomeDeliveryApplicationFailure::Interrupted {
                sent_parts,
                progress,
                message,
            }) => Ok(json!({
                "deliveryId": self.delivery.delivery_id,
                "workItemId": self.delivery.work_item_id,
                "sentParts": sent_parts,
                "totalParts": self.delivery.segments.len(),
                "complete": false,
                "deliveryState": "delivery_failed",
                "hostConfirmation": "unknown",
                "progress": progress,
                "error": message,
                "nextAction": self.delivery.next_action,
            })),
            Err(OutcomeDeliveryApplicationFailure::HostAdapter { message }) => Ok(json!({
                "deliveryId": self.delivery.delivery_id,
                "workItemId": self.delivery.work_item_id,
                "deliveryState": "delivery_failed",
                "hostConfirmation": "unknown",
                "error": message,
                "nextAction": self.delivery.next_action,
            })),
        }
    }
}

pub struct OutcomeDeliveryApplicationRequest<'a> {
    pub repository: &'a Path,
    pub work_item_id: &'a str,
    pub delivery: OutcomeDelivery,
    pub supplied_progress: Option<OutcomeDeliveryProgress>,
}

pub trait OutcomeDeliveryApplicationHost: OutcomeMessageHost {
    fn delivery_mode(&self) -> &'static str;
    fn is_return_only(&self) -> bool;
    fn returned_segment_count(&self) -> Option<usize>;
}

impl OutcomeDeliveryApplicationHost for ConfiguredOutcomeMessageHost {
    fn delivery_mode(&self) -> &'static str {
        ConfiguredOutcomeMessageHost::mode(self)
    }

    fn is_return_only(&self) -> bool {
        ConfiguredOutcomeMessageHost::is_return_only(self)
    }

    fn returned_segment_count(&self) -> Option<usize> {
        ConfiguredOutcomeMessageHost::returned_segment_count(self)
    }
}

fn outcome_delivery_progress_path(repository: &Path, work_item_id: &str) -> PathBuf {
    repository
        .join(".ai/outcome-delivery")
        .join(format!("{work_item_id}.progress.json"))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OutcomeDispatchOrigin {
    UnknownArchiveHistory,
    BoundManagedArchive,
}

impl OutcomeDispatchOrigin {
    pub fn verified_archive_origin(allows_initial_host_dispatch: bool) -> Self {
        if allows_initial_host_dispatch {
            Self::BoundManagedArchive
        } else {
            Self::UnknownArchiveHistory
        }
    }
}

pub fn deliver_prepared_outcome(
    request: OutcomeDeliveryApplicationRequest<'_>,
) -> Result<OutcomeDeliveryApplicationResult, AgentError> {
    deliver_prepared_outcome_with_origin(request, OutcomeDispatchOrigin::UnknownArchiveHistory)
}

pub fn deliver_prepared_outcome_with_origin(
    request: OutcomeDeliveryApplicationRequest<'_>,
    origin: OutcomeDispatchOrigin,
) -> Result<OutcomeDeliveryApplicationResult, AgentError> {
    match configured_outcome_host() {
        Ok(mut host) => deliver_prepared_outcome_with_host_origin(request, &mut host, origin),
        Err(error) => {
            validate_prepared_outcome_identity(&request)?;
            validate_outcome_delivery(&request.delivery)?;
            Ok(outcome_delivery_result(
                request.delivery,
                Err(outcome_host_failure(error)),
                "unavailable".into(),
                None,
            ))
        }
    }
}

fn validate_prepared_outcome_identity(
    request: &OutcomeDeliveryApplicationRequest<'_>,
) -> Result<(), AgentError> {
    if request.delivery.work_item_id != request.work_item_id
        || request.work_item_id.is_empty()
        || !request
            .work_item_id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        return Err(AgentError::State {
            path: PathBuf::from("<outcome-delivery>"),
            message: "prepared Outcome work item identity does not match delivery request".into(),
        });
    }
    Ok(())
}

fn outcome_host_failure(error: AgentError) -> OutcomeDeliveryApplicationFailure {
    OutcomeDeliveryApplicationFailure::HostAdapter {
        message: error.to_string(),
    }
}

pub fn deliver_prepared_outcome_with_host<S: OutcomeDeliveryApplicationHost>(
    request: OutcomeDeliveryApplicationRequest<'_>,
    host: &mut S,
) -> Result<OutcomeDeliveryApplicationResult, AgentError> {
    deliver_prepared_outcome_with_host_origin(
        request,
        host,
        OutcomeDispatchOrigin::UnknownArchiveHistory,
    )
}

enum OutcomeReceiptRoute {
    ReturnOnly,
    ManagedExternal,
}

pub fn deliver_prepared_outcome_with_host_origin<S: OutcomeDeliveryApplicationHost>(
    request: OutcomeDeliveryApplicationRequest<'_>,
    host: &mut S,
    origin: OutcomeDispatchOrigin,
) -> Result<OutcomeDeliveryApplicationResult, AgentError> {
    validate_prepared_outcome_identity(&request)?;
    let OutcomeDeliveryApplicationRequest {
        repository,
        work_item_id: _,
        mut delivery,
        supplied_progress,
    } = request;
    validate_outcome_delivery(&delivery)?;
    let host_delivery_mode = host.delivery_mode().to_owned();
    use outcome_receipt_route_rule::outcome_receipt_route;

    let (route, progress) =
        outcome_receipt_route!(host.is_return_only(), supplied_progress.as_ref());
    let report = match route {
        OutcomeReceiptRoute::ReturnOnly => match deliver_outcome(&delivery, host, progress) {
            Ok(mut report) => {
                delivery.delivery_state = "returned_to_consumer".into();
                delivery.host_confirmation = "unknown".into();
                report.delivery_state = "unknown".into();
                report.host_confirmation = "unknown".into();
                report.progress = OutcomeDeliveryProgress::new(&delivery);
                report.duplicate_risk = false;
                report.next_action = "The complete Outcome was returned locally; host acceptance and display are unknown.".into();
                Ok(report)
            }
            Err(error) => Err(outcome_host_failure(error)),
        },
        OutcomeReceiptRoute::ManagedExternal => {
            match outcome_dispatch_journal::dispatch(repository, &delivery, progress, host, origin)
            {
                Ok(dispatched) => {
                    delivery.delivery_state = dispatched.report.delivery_state.clone();
                    delivery.host_confirmation = dispatched.report.host_confirmation.clone();
                    delivery.next_action = dispatched.report.next_action.clone();
                    delivery.error = dispatched.detail;
                    Ok(dispatched.report)
                }
                Err(error) => Err(outcome_host_failure(error)),
            }
        }
    };
    Ok(outcome_delivery_result(
        delivery,
        report,
        host_delivery_mode,
        host.returned_segment_count(),
    ))
}

fn outcome_delivery_result(
    mut delivery: OutcomeDelivery,
    report: Result<OutcomeDeliveryReport, OutcomeDeliveryApplicationFailure>,
    host_delivery_mode: String,
    returned_segment_events: Option<usize>,
) -> OutcomeDeliveryApplicationResult {
    let host_display_confirmation = match &report {
        Ok(report) => report.host_confirmation.clone(),
        Err(_) => "unknown".into(),
    };
    let handoff = match &report {
        Ok(report) if report.delivery_state == "delivery_pending" => format!(
            "{}\n\nDelivery status: host acceptance is not confirmed. {}",
            delivery.body, report.next_action
        ),
        Ok(_) => delivery.body.clone(),
        Err(failure) => {
            delivery.delivery_state = "delivery_failed".into();
            delivery.host_confirmation = "unknown".into();
            let detail = match failure {
                OutcomeDeliveryApplicationFailure::Interrupted {
                    sent_parts,
                    message,
                    ..
                } => {
                    delivery.error = Some(message.clone());
                    delivery.next_action = "Check returned delivery progress before retrying the same Outcome; do not archive again.".into();
                    format!(
                        "delivery or progress recording was interrupted after {sent_parts} part(s)"
                    )
                }
                OutcomeDeliveryApplicationFailure::HostAdapter { message } => {
                    delivery.error = Some(message.clone());
                    delivery.next_action =
                        "Use the full local Outcome handoff; resolve the host or local delivery-state error before dispatch, and do not archive again."
                            .into();
                    "host adapter failed".into()
                }
            };
            format!(
                "{}\n\nDelivery status: {detail}. {}",
                delivery.body, delivery.next_action
            )
        }
    };
    OutcomeDeliveryApplicationResult {
        delivery,
        report,
        host_delivery_mode,
        host_display_confirmation,
        returned_segment_events,
        handoff,
    }
}

impl AgentExitCode {
    pub const fn code(self) -> i32 {
        self as i32
    }
}

#[derive(Debug, Error)]
pub enum AgentError {
    #[error("repository is not attached: {0}")]
    Unattached(PathBuf),
    #[error("cannot read {path}: {source}")]
    Read { path: PathBuf, source: io::Error },
    #[error("invalid agent repository state at {path}: {message}")]
    State { path: PathBuf, message: String },
    #[error("repository discovery failed: {0}")]
    Git(String),
    #[error("Outcome delivery failed after {sent_parts} part(s): {message}")]
    DeliveryFailed {
        sent_parts: usize,
        progress: Box<OutcomeDeliveryProgress>,
        message: String,
    },
}

pub fn deliver_outcome<S: OutcomeMessageHost>(
    delivery: &OutcomeDelivery,
    host: &mut S,
    progress: Option<&OutcomeDeliveryProgress>,
) -> Result<OutcomeDeliveryReport, AgentError> {
    validate_outcome_delivery(delivery)?;
    let mut progress = progress
        .cloned()
        .unwrap_or_else(|| OutcomeDeliveryProgress::new(delivery));
    progress.validate_for(delivery)?;
    let capabilities = host.capabilities();
    let confirmed_parts = progress.confirmed.len();
    let mut sent_parts = confirmed_parts;
    for segment in delivery.segments.iter().skip(confirmed_parts) {
        let receipt = match host.send_message(segment) {
            Ok(receipt) => receipt,
            Err(error) => {
                return Err(AgentError::DeliveryFailed {
                    sent_parts,
                    progress: Box::new(progress),
                    message: error.to_string(),
                });
            }
        };
        sent_parts += 1;
        if let Err(error) = progress.record(delivery, segment, receipt) {
            return Err(AgentError::DeliveryFailed {
                sent_parts,
                progress: Box::new(progress),
                message: error.to_string(),
            });
        }
    }
    let complete = sent_parts == delivery.segments.len();
    let accepted = progress.confirmed.len() == delivery.segments.len();
    let displayed = accepted
        && progress
            .confirmed
            .iter()
            .all(|receipt| receipt.displayed == Some(true));
    let (delivery_state, host_confirmation) = if displayed && complete {
        ("display_confirmed", "display_confirmed")
    } else if accepted && complete {
        ("host_accepted", "accepted")
    } else {
        ("unknown", "unknown")
    };
    Ok(OutcomeDeliveryReport {
        delivery_id: delivery.delivery_id.to_string(),
        work_item_id: delivery.work_item_id.clone(),
        sent_parts,
        total_parts: delivery.segments.len(),
        complete,
        delivery_state: delivery_state.into(),
        host_confirmation: host_confirmation.into(),
        progress,
        duplicate_risk: confirmed_parts < sent_parts && !capabilities.idempotency && !accepted,
        next_action: if host_confirmation == "unknown" {
            "Host acceptance/display is unknown; do not claim that a user saw or approved the message.".into()
        } else {
            "The host accepted the assistant message segments; this does not prove that a person read or approved them.".into()
        },
    })
}

pub fn ensure_same_outcome_delivery(
    expected: &OutcomeDelivery,
    candidate: &OutcomeDelivery,
) -> Result<(), AgentError> {
    if expected.delivery_id != candidate.delivery_id
        || expected.work_item_id != candidate.work_item_id
        || expected.archive_identity != candidate.archive_identity
        || expected.language != candidate.language
        || expected.body_digest != candidate.body_digest
    {
        return Err(AgentError::State {
            path: PathBuf::from("<outcome-delivery>"),
            message:
                "delivery identity is stale or mismatched; do not deliver it as the current result"
                    .into(),
        });
    }
    Ok(())
}

fn validate_outcome_delivery(delivery: &OutcomeDelivery) -> Result<(), AgentError> {
    if delivery.schema_version != 1 || delivery.view != "full" {
        return Err(AgentError::State {
            path: PathBuf::from("<outcome-delivery>"),
            message: "unsupported or non-full Outcome delivery payload".into(),
        });
    }
    if cockpit_core::Digest::sha256_bytes(delivery.body.as_bytes()) != delivery.body_digest {
        return Err(AgentError::State {
            path: PathBuf::from("<outcome-delivery>"),
            message: "Outcome delivery body digest does not match".into(),
        });
    }
    if delivery.segments.is_empty() {
        return Err(AgentError::State {
            path: PathBuf::from("<outcome-delivery>"),
            message: "Outcome delivery has no message segments".into(),
        });
    }
    let total = delivery.segments.len() as u32;
    let mut reassembled = String::new();
    for (index, segment) in delivery.segments.iter().enumerate() {
        if segment.schema_version != 1
            || segment.delivery_id != delivery.delivery_id
            || segment.work_item_id != delivery.work_item_id
            || segment.archive_identity != delivery.archive_identity
            || segment.language != delivery.language
            || segment.part != index as u32 + 1
            || segment.total_parts != total
            || cockpit_core::Digest::sha256_bytes(segment.body.as_bytes()) != segment.body_digest
        {
            return Err(AgentError::State {
                path: PathBuf::from("<outcome-delivery>"),
                message: "Outcome delivery segment identity or digest is invalid".into(),
            });
        }
        reassembled.push_str(&segment.body);
    }
    if reassembled != delivery.body {
        return Err(AgentError::State {
            path: PathBuf::from("<outcome-delivery>"),
            message: "Outcome delivery segments do not reassemble to the full body".into(),
        });
    }
    Ok(())
}

pub fn canonical_manifest_path(root: &Path) -> PathBuf {
    root.join(".ai/agent-interface.json")
}

pub fn first_start_procedure() -> &'static str {
    agent_first_start_body()
}

pub fn load_agent_context(root: &Path) -> Result<AgentRepositoryContext, AgentError> {
    let requested_root = fs::canonicalize(root).map_err(|source| AgentError::Read {
        path: root.into(),
        source,
    })?;
    let git = GitRepository::discover(&requested_root)
        .map_err(|error| AgentError::Git(error.to_string()))?;
    let repository_root = fs::canonicalize(git.root()).map_err(|source| AgentError::Read {
        path: git.root().to_path_buf(),
        source,
    })?;
    let manifest_path = canonical_manifest_path(&repository_root);
    reject_symlink(&repository_root.join(".ai"))?;
    let migrations = repository_root.join(".ai/migrations");
    match fs::symlink_metadata(&migrations) {
        Ok(meta) if meta.is_dir() && !meta.file_type().is_symlink() => {
            let pending = migrations.join(cockpit_protocol::REPOSITORY_MIGRATION_PENDING_FILENAME);
            match fs::symlink_metadata(&pending) {
                Ok(_) => return Err(AgentError::State { path: pending, message: "repository migration is incomplete; keep the checkout quiescent and preserve the recorded intent".into() }),
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {},
                Err(source) => return Err(AgentError::Read { path: pending, source }),
            }
        }
        Ok(_) => {
            return Err(AgentError::State {
                path: migrations,
                message: "repository migration custody cannot be observed".into(),
            });
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(source) => {
            return Err(AgentError::Read {
                path: migrations,
                source,
            });
        }
    }
    reject_symlink(&manifest_path)?;
    let manifest: AgentInterfaceManifest = read_bounded_json(&manifest_path)?;
    validate_protocol_version(manifest.protocol_version).map_err(|error| AgentError::State {
        path: manifest_path.clone(),
        message: error.to_string(),
    })?;
    validate_agent_interface_version(manifest.interface_version).map_err(|error| {
        AgentError::State {
            path: manifest_path.clone(),
            message: error.to_string(),
        }
    })?;
    if manifest.schema_version != 1 {
        return Err(AgentError::State {
            path: manifest_path.clone(),
            message: format!(
                "unsupported manifest schema version {}",
                manifest.schema_version
            ),
        });
    }
    if manifest.root_binding.binding_type != "manifest-parent" {
        return Err(AgentError::State {
            path: manifest_path.clone(),
            message: format!(
                "unsupported root binding type {}",
                manifest.root_binding.binding_type
            ),
        });
    }
    let config_path = repository_root.join(".ai/cockpit.toml");
    reject_symlink(&config_path)?;
    let config: RepositoryConfig =
        toml::from_str(&read_bounded_text(&config_path)?).map_err(|error| AgentError::State {
            path: config_path.clone(),
            message: error.to_string(),
        })?;
    validate_protocol_version(config.protocol_version).map_err(|error| AgentError::State {
        path: config_path.clone(),
        message: error.to_string(),
    })?;
    config
        .repository_id
        .parse::<cockpit_core::Digest>()
        .map_err(|_| AgentError::State {
            path: config_path.clone(),
            message: "repository identity must be sha256:<64 lowercase hexadecimal characters>"
                .into(),
        })?;
    if config.repository_id != manifest.repository_id {
        return Err(AgentError::State {
            path: manifest_path,
            message: "manifest repositoryId does not match cockpit.toml".into(),
        });
    }
    if config.repository_schema_version != manifest.repository_schema_version {
        return Err(AgentError::State {
            path: manifest_path,
            message:
                "repository schema versions disagree between cockpit.toml and agent-interface.json"
                    .into(),
        });
    }
    Ok(AgentRepositoryContext {
        root: repository_root,
        manifest_path,
        repository_id: config.repository_id,
        manifest,
    })
}

pub fn repository_id_from_manifest(root: &Path) -> Result<String, AgentError> {
    Ok(load_agent_context(root)?.repository_id)
}

pub fn detect_providers(root: &Path) -> Result<Vec<DetectionResult>, AgentError> {
    let context = load_agent_context(root)?;
    let mut results = Vec::new();
    for provider in all_providers() {
        let target = resolve_provider_target(&context.root, &provider)?;
        if !surface_is_discoverable(&context.root, &provider, &target) {
            continue;
        }
        results.push(inspect_target(&provider, target)?);
    }
    results.sort_by(|left, right| left.target.cmp(&right.target));
    Ok(results)
}

pub fn plan_install(root: &Path, provider: AgentProvider) -> Result<AdapterPlan, AgentError> {
    let context = load_agent_context(root)?;
    let target = resolve_provider_target(&context.root, &provider)?;
    let inspection = inspect_target(&provider, target.clone())?;
    Ok(AdapterPlan {
        provider,
        target,
        repository_id: context.repository_id,
        current_digest: inspection.current_digest,
        executable: inspection.conflict.is_none(),
        conflict: inspection.conflict,
    })
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PendingAdapterInstall {
    schema_version: u32,
    owner: cockpit_protocol::ManagedAdapterRecord,
    previous_target_digest: Option<cockpit_core::Digest>,
    installed_target_digest: cockpit_core::Digest,
}

fn adapter_install_git_dir(root: &Path) -> Result<PathBuf, AgentError> {
    GitRepository::discover(root)
        .and_then(|git| git.topology())
        .map(|topology| topology.git_dir)
        .map_err(|error| AgentError::Git(error.to_string()))
}

fn pending_adapter_path(git_dir: &Path, provider: &AgentProvider) -> PathBuf {
    git_dir.join(format!(".{}.install-pending.json", provider_name(provider)))
}

fn adapter_install_conflict(path: &Path) -> AgentError {
    AgentError::State {
        path: path.into(),
        message: "adapter installation ownership or content changed; left both files untouched"
            .into(),
    }
}

fn optional_regular_bytes(path: &Path) -> Result<Option<Vec<u8>>, AgentError> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() => read_bounded_bytes(path).map(Some),
        Ok(_) => Err(adapter_install_conflict(path)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(source) => Err(AgentError::Read {
            path: path.into(),
            source,
        }),
    }
}

fn optional_install_record<T: DeserializeOwned>(path: &Path) -> Result<Option<T>, AgentError> {
    optional_regular_bytes(path)?
        .map(|bytes| serde_json::from_slice(&bytes).map_err(|_| adapter_install_conflict(path)))
        .transpose()
}

fn write_adapter_install_file(path: &Path, bytes: &[u8]) -> Result<(), AgentError> {
    atomic_write(path, bytes)?;
    #[cfg(unix)]
    File::open(path.parent().expect("atomic write guarantees a parent"))
        .and_then(|directory| directory.sync_all())
        .map_err(|source| AgentError::Read {
            path: path.into(),
            source,
        })?;
    Ok(())
}

fn lock_adapter_install(
    git_dir: &Path,
    target: &Path,
    target_name: &str,
) -> Result<File, AgentError> {
    let target_key = cockpit_core::Digest::sha256_bytes(target_name.as_bytes());
    let lock_path = git_dir.join(format!(
        "cockpit-adapter-install-{}.lock",
        &target_key.to_string()[7..]
    ));
    match fs::symlink_metadata(&lock_path) {
        Ok(metadata) if metadata.is_file() => reject_symlink(&lock_path)?,
        Ok(_) => return Err(adapter_install_conflict(&lock_path)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(source) => {
            return Err(AgentError::Read {
                path: lock_path,
                source,
            });
        }
    }
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&lock_path)
        .map_err(|source| AgentError::Read {
            path: lock_path.clone(),
            source,
        })?;
    for _ in 0..20 {
        match lock.try_lock() {
            Ok(()) => return Ok(lock),
            Err(std::fs::TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(25)),
            Err(std::fs::TryLockError::Error(source)) => {
                return Err(AgentError::Read {
                    path: lock_path,
                    source,
                });
            }
        }
    }
    Err(AgentError::State {
        path: target.into(),
        message: "another installation is using this adapter target; retry the same operation"
            .into(),
    })
}

fn validate_pending_adapter_install(
    pending: &PendingAdapterInstall,
    context: &AgentRepositoryContext,
    provider: &AgentProvider,
    target: &Path,
    text: &str,
    section: &str,
) -> Result<(), AgentError> {
    if pending.schema_version != 1
        || cockpit_core::Digest::sha256_bytes(text.as_bytes()) != pending.installed_target_digest
    {
        return Err(adapter_install_conflict(target));
    }
    verify_record(&pending.owner, provider, context, target, section)
}

fn installed_adapter_can_resume(
    context: &AgentRepositoryContext,
    provider: &AgentProvider,
    target: &Path,
    ownership_path: &Path,
) -> Option<()> {
    if optional_regular_bytes(ownership_path).ok()?.is_some() {
        return None;
    }
    let pending_path =
        pending_adapter_path(&adapter_install_git_dir(&context.root).ok()?, provider);
    let pending = optional_install_record::<PendingAdapterInstall>(&pending_path).ok()??;
    let text = read_bounded_text(target).ok()?;
    let section = managed_section(&text, target).ok()??;
    validate_pending_adapter_install(&pending, context, provider, target, &text, section).ok()
}

pub fn install_adapter(root: &Path, provider: AgentProvider) -> Result<AdapterReceipt, AgentError> {
    install_adapter_with_publication_hook(root, provider, || {})
}

fn install_adapter_with_publication_hook(
    root: &Path,
    provider: AgentProvider,
    after_target_publication: impl FnOnce(),
) -> Result<AdapterReceipt, AgentError> {
    let context = load_agent_context(root)?;
    let target = resolve_provider_target(&context.root, &provider)?;
    let target_name = relative_target(&context.root, &target)?;
    let git_dir = adapter_install_git_dir(&context.root)?;
    let _lock = lock_adapter_install(&git_dir, &target, &target_name)?;
    if resolve_provider_target(&context.root, &provider)? != target {
        return Err(adapter_install_conflict(&target));
    }

    let ownership_dir = context.root.join(".ai/adapters");
    reject_existing_components(&context.root, &ownership_dir)?;
    fs::create_dir_all(&ownership_dir).map_err(|source| AgentError::Read {
        path: ownership_dir.clone(),
        source,
    })?;
    reject_symlink(&ownership_dir)?;
    let ownership_path = ownership_dir.join(format!("{}.json", provider_name(&provider)));
    let pending_path = pending_adapter_path(&git_dir, &provider);

    let existing = optional_regular_bytes(&target)?;
    let existing_text = existing
        .as_deref()
        .map(std::str::from_utf8)
        .transpose()
        .map_err(|_| AgentError::State {
            path: target.clone(),
            message: "adapter target is not valid UTF-8".into(),
        })?;
    let section = existing_text
        .map(|text| managed_section(text, &target))
        .transpose()?
        .flatten();

    let owner = if let Some(owner) =
        optional_install_record::<cockpit_protocol::ManagedAdapterRecord>(&ownership_path)?
    {
        let section = section.ok_or_else(|| adapter_install_conflict(&ownership_path))?;
        verify_record(&owner, &provider, &context, &target, section)?;
        owner
    } else {
        let pending = optional_install_record::<PendingAdapterInstall>(&pending_path)?;
        let owner = if let Some(section) = section {
            let pending = pending.ok_or_else(|| adapter_install_conflict(&ownership_path))?;
            let text = existing_text.ok_or_else(|| adapter_install_conflict(&target))?;
            validate_pending_adapter_install(
                &pending, &context, &provider, &target, text, section,
            )?;
            pending.owner
        } else {
            let block = managed_block(&provider, &context.repository_id);
            let owner = cockpit_protocol::ManagedAdapterRecord {
                provider: provider.clone(),
                adapter_version: 1,
                target: target_name,
                mode: "managed-section".into(),
                repository_id: context.repository_id.clone(),
                installed_digest: sha256_bytes(block.as_bytes()),
            };
            let mut content = existing.clone().unwrap_or_default();
            if !content.is_empty() && !content.ends_with(b"\n") {
                content.push(b'\n');
            }
            content.extend_from_slice(block.as_bytes());
            if content.len() as u64 > MAX_AGENT_METADATA_BYTES {
                return Err(AgentError::State {
                    path: target.clone(),
                    message: format!(
                        "installed adapter exceeds {MAX_AGENT_METADATA_BYTES} byte bound"
                    ),
                });
            }
            let planned = PendingAdapterInstall {
                schema_version: 1,
                owner: owner.clone(),
                previous_target_digest: existing.as_deref().map(cockpit_core::Digest::sha256_bytes),
                installed_target_digest: cockpit_core::Digest::sha256_bytes(&content),
            };
            match pending {
                Some(pending) if pending == planned => {}
                Some(_) => return Err(adapter_install_conflict(&target)),
                None => write_adapter_install_file(
                    &pending_path,
                    &serde_json::to_vec(&planned)
                        .map_err(|_| adapter_install_conflict(&pending_path))?,
                )?,
            }
            if optional_regular_bytes(&target)? != existing {
                return Err(adapter_install_conflict(&target));
            }
            write_adapter_install_file(&target, &content)?;
            after_target_publication();
            if optional_regular_bytes(&target)?.as_deref() != Some(content.as_slice()) {
                return Err(adapter_install_conflict(&target));
            }
            owner
        };
        if optional_regular_bytes(&ownership_path)?.is_some() {
            return Err(adapter_install_conflict(&ownership_path));
        }
        write_adapter_install_file(
            &ownership_path,
            &serde_json::to_vec_pretty(&owner)
                .map_err(|_| adapter_install_conflict(&ownership_path))?,
        )?;
        owner
    };

    if optional_install_record::<PendingAdapterInstall>(&pending_path)
        .ok()
        .flatten()
        .is_some_and(|pending| pending.schema_version == 1 && pending.owner == owner)
    {
        let _ = fs::remove_file(&pending_path);
    }
    Ok(AdapterReceipt {
        provider,
        target,
        ownership_path,
        repository_id: context.repository_id,
        installed_digest: owner.installed_digest,
    })
}

pub fn doctor(root: &Path) -> Result<cockpit_protocol::AgentDoctorReport, AgentError> {
    let requested_root = fs::canonicalize(root).map_err(|source| AgentError::Read {
        path: root.into(),
        source,
    })?;
    let manifest_path = canonical_manifest_path(&requested_root);
    let config_path = requested_root.join(".ai/cockpit.toml");
    if !config_path.is_file() || !manifest_path.is_file() {
        return Ok(cockpit_protocol::AgentDoctorReport {
            schema_version: 1,
            state: AgentState::Unattached.as_str().into(),
            repository_id: None,
            attachment: cockpit_protocol::AgentDoctorCheck {
                state: "missing".into(),
            },
            manifest: cockpit_protocol::AgentDoctorCheck {
                state: "missing".into(),
            },
            adapters: Vec::new(),
            interfaces: cockpit_protocol::AgentDoctorInterfaces {
                cli: "unavailable".into(),
                mcp: "unavailable".into(),
            },
            problems: vec!["repository is not attached".into()],
            safe_actions: vec!["run ai-cockpit attach --repo <path>".into()],
        });
    }

    let context = match load_agent_context(&requested_root) {
        Ok(context) => context,
        Err(error) => {
            let message = error.to_string();
            return Ok(cockpit_protocol::AgentDoctorReport {
                schema_version: 1,
                state: AgentState::Conflict.as_str().into(),
                repository_id: None,
                attachment: cockpit_protocol::AgentDoctorCheck {
                    state: "invalid".into(),
                },
                manifest: cockpit_protocol::AgentDoctorCheck {
                    state: "invalid".into(),
                },
                adapters: Vec::new(),
                interfaces: cockpit_protocol::AgentDoctorInterfaces {
                    cli: "unknown".into(),
                    mcp: "unknown".into(),
                },
                problems: vec![message],
                safe_actions: vec!["repair the attached repository facts and rerun doctor".into()],
            });
        }
    };

    let mut adapters = Vec::new();
    let mut problems = Vec::new();
    let mut installed_count = 0_usize;
    let mut pending_install_actions = Vec::new();
    for provider in all_providers() {
        let target = match resolve_provider_target(&context.root, &provider) {
            Ok(target) => target,
            Err(error) => {
                let target = canonical_provider_target(&context.root, &provider);
                let target_name = relative_target(&context.root, &target)?;
                adapters.push(cockpit_protocol::AgentDoctorAdapter {
                    provider,
                    state: "conflict".into(),
                    target: target_name.clone(),
                });
                problems.push(format!("{target_name}: {error}"));
                continue;
            }
        };
        let target_name = relative_target(&context.root, &target)?;
        let ownership_path = context
            .root
            .join(".ai/adapters")
            .join(format!("{}.json", provider_name(&provider)));
        let target_exists = target.exists();
        let record_exists = ownership_path.exists();
        let mut state = "not_installed";
        if target_exists {
            match inspect_target(&provider, target.clone()) {
                Ok(inspection) if inspection.conflict.is_some() => {
                    state = "conflict";
                    problems.push(format!(
                        "{} has duplicate or incomplete managed markers",
                        target_name
                    ));
                }
                Ok(inspection) if inspection.state == "installed" => {
                    let owned_by_provider = read_bounded_text(&target)
                        .ok()
                        .and_then(|text| {
                            managed_section(&text, &target)
                                .ok()
                                .flatten()
                                .map(String::from)
                        })
                        .and_then(|section| {
                            managed_section_provider(&section)
                                .map(|name| name == provider_name(&provider))
                        })
                        .unwrap_or(false);
                    if !owned_by_provider {
                        continue;
                    }
                    match read_managed_record(&ownership_path) {
                        Ok(record)
                            if record.provider == provider
                                && record.repository_id == context.repository_id
                                && record.target == target_name
                                && record.adapter_version == 1
                                && record.mode == "managed-section"
                                && inspection.current_digest.as_deref()
                                    == Some(record.installed_digest.as_str()) =>
                        {
                            state = "installed";
                            installed_count += 1;
                        }
                        Ok(record) => {
                            state = "conflict";
                            let identity_matches = record.provider == provider
                                && record.repository_id == context.repository_id
                                && record.target == target_name
                                && record.adapter_version == 1
                                && record.mode == "managed-section";
                            if identity_matches {
                                let actual =
                                    inspection.current_digest.as_deref().unwrap_or("unknown");
                                problems.push(format!(
                                    "{} has no matching repository-owned adapter record: expected digest {}, actual digest {}",
                                    target_name, record.installed_digest, actual
                                ));
                            } else {
                                problems.push(format!(
                                    "{} has no matching repository-owned adapter record",
                                    target_name
                                ));
                            }
                        }
                        Err(_)
                            if installed_adapter_can_resume(
                                &context,
                                &provider,
                                &target,
                                &ownership_path,
                            )
                            .is_some() =>
                        {
                            state = "recovery_pending";
                            pending_install_actions.push(format!(
                                "run ai-cockpit agent install --repo <path> --provider {}",
                                provider_name(&provider)
                            ));
                        }
                        Err(_) => {
                            state = "conflict";
                            problems.push(format!(
                                "{} has no matching repository-owned adapter record",
                                target_name
                            ));
                        }
                    }
                }
                Ok(_) => {
                    if record_exists {
                        state = "conflict";
                        problems.push(format!(
                            "{} has an ownership record without a managed section",
                            target_name
                        ));
                    } else {
                        state = "available";
                    }
                }
                Err(error) => {
                    state = "conflict";
                    problems.push(error.to_string());
                }
            }
        } else if record_exists {
            state = "conflict";
            problems.push(format!(
                "{} ownership record exists but its target is missing",
                target_name
            ));
        } else if surface_is_discoverable(&context.root, &provider, &target) {
            state = "available";
        }
        if state != "not_installed" {
            adapters.push(cockpit_protocol::AgentDoctorAdapter {
                provider,
                state: state.into(),
                target: target_name,
            });
        }
    }

    let cli = if context.manifest.interfaces.cli.available {
        "available"
    } else {
        "unavailable"
    };
    let mcp = if context.manifest.interfaces.mcp.available {
        "available"
    } else {
        "unavailable"
    };
    let has_conflict = adapters.iter().any(|adapter| adapter.state == "conflict");
    let has_available = adapters.iter().any(|adapter| adapter.state == "available");
    let state = if has_conflict {
        AgentState::Conflict
    } else if installed_count > 0 && context.manifest.interfaces.cli.available {
        if context.manifest.interfaces.mcp.available {
            AgentState::Verified
        } else {
            AgentState::Degraded
        }
    } else if has_available || !pending_install_actions.is_empty() {
        AgentState::DiscoveryAvailable
    } else {
        AgentState::Attached
    };
    let mut safe_actions = pending_install_actions;
    if has_available {
        safe_actions
            .push("run ai-cockpit agent install --repo <path> --provider <provider>".into());
    }
    if has_conflict {
        safe_actions.push("review the conflicting adapter surface before repair or detach".into());
    }
    if installed_count > 0 && !context.manifest.interfaces.mcp.available {
        safe_actions
            .push("use the repository-bound CLI; configure MCP separately if desired".into());
    }
    Ok(cockpit_protocol::AgentDoctorReport {
        schema_version: 1,
        state: state.as_str().into(),
        repository_id: Some(context.repository_id),
        attachment: cockpit_protocol::AgentDoctorCheck {
            state: "attached".into(),
        },
        manifest: cockpit_protocol::AgentDoctorCheck {
            state: "valid".into(),
        },
        adapters,
        interfaces: cockpit_protocol::AgentDoctorInterfaces {
            cli: cli.into(),
            mcp: mcp.into(),
        },
        problems,
        safe_actions,
    })
}

pub fn detach_adapter(root: &Path, provider: AgentProvider) -> Result<(), AgentError> {
    let context = load_agent_context(root)?;
    let target = resolve_provider_target(&context.root, &provider)?;
    let ownership_path = context
        .root
        .join(".ai/adapters")
        .join(format!("{}.json", provider_name(&provider)));
    let record = read_managed_record(&ownership_path)?;
    let text = read_bounded_text(&target)?;
    let section = managed_section(&text, &target)?.ok_or_else(|| AgentError::State {
        path: target.clone(),
        message: "managed adapter section is missing".into(),
    })?;
    verify_record(&record, &provider, &context, &target, section)?;
    let new_text = text.replacen(section, "", 1);
    atomic_write(&target, new_text.as_bytes())?;
    if let Err(error) = remove_owned_record(&ownership_path) {
        let _ = atomic_write(&target, text.as_bytes());
        return Err(error);
    }
    Ok(())
}

pub fn repair_adapter(root: &Path, provider: AgentProvider) -> Result<AdapterReceipt, AgentError> {
    let context = load_agent_context(root)?;
    let target = resolve_provider_target(&context.root, &provider)?;
    let ownership_path = context
        .root
        .join(".ai/adapters")
        .join(format!("{}.json", provider_name(&provider)));
    let record = read_managed_record(&ownership_path)?;
    let text = read_bounded_text(&target)?;
    let section = managed_section(&text, &target)?.ok_or_else(|| AgentError::State {
        path: target.clone(),
        message: "managed adapter section is missing; refusing automatic repair".into(),
    })?;
    verify_record_identity(&record, &provider, &context, &target, section)?;
    let installed_digest = sha256_bytes(section.as_bytes());
    if record.installed_digest != installed_digest {
        let repaired = cockpit_protocol::ManagedAdapterRecord {
            installed_digest: installed_digest.clone(),
            ..record
        };
        let record_bytes =
            serde_json::to_vec_pretty(&repaired).map_err(|error| AgentError::State {
                path: ownership_path.clone(),
                message: error.to_string(),
            })?;
        atomic_write(&ownership_path, &record_bytes)?;
    }
    Ok(AdapterReceipt {
        provider,
        target,
        ownership_path,
        repository_id: context.repository_id,
        installed_digest,
    })
}

fn read_managed_record(path: &Path) -> Result<cockpit_protocol::ManagedAdapterRecord, AgentError> {
    read_bounded_json(path).map_err(|error| AgentError::State {
        path: path.into(),
        message: format!("invalid or missing managed adapter ownership record: {error}"),
    })
}

fn verify_record(
    record: &cockpit_protocol::ManagedAdapterRecord,
    provider: &AgentProvider,
    context: &AgentRepositoryContext,
    target: &Path,
    section: &str,
) -> Result<(), AgentError> {
    verify_record_identity(record, provider, context, target, section)?;
    let digest = sha256_bytes(section.as_bytes());
    if record.installed_digest != digest {
        return Err(AgentError::State {
            path: target.into(),
            message: format!(
                "managed adapter content or ownership does not match; expected digest {}, actual digest {}",
                record.installed_digest, digest
            ),
        });
    }
    Ok(())
}

fn verify_record_identity(
    record: &cockpit_protocol::ManagedAdapterRecord,
    provider: &AgentProvider,
    context: &AgentRepositoryContext,
    target: &Path,
    section: &str,
) -> Result<(), AgentError> {
    let target_name = relative_target(&context.root, target)?;
    if record.provider != *provider
        || record.adapter_version != 1
        || record.mode != "managed-section"
        || record.repository_id != context.repository_id
        || record.target != target_name
        || managed_section_provider(section) != Some(provider_name(provider))
        || managed_section_repository_id(section) != Some(context.repository_id.as_str())
    {
        return Err(AgentError::State {
            path: target.into(),
            message: "managed adapter ownership identity does not match; refusing operation".into(),
        });
    }
    Ok(())
}

fn remove_owned_record(path: &Path) -> Result<(), AgentError> {
    reject_symlink(path)?;
    fs::remove_file(path).map_err(|source| AgentError::Read {
        path: path.into(),
        source,
    })
}

pub fn sha256_file(path: &Path) -> Result<String, AgentError> {
    reject_symlink(path)?;
    let mut file = File::open(path).map_err(|source| AgentError::Read {
        path: path.into(),
        source,
    })?;
    let mut hasher = Sha256::new();
    let mut buffer = [0_u8; 8192];
    let mut total = 0_u64;
    loop {
        let count = file.read(&mut buffer).map_err(|source| AgentError::Read {
            path: path.into(),
            source,
        })?;
        if count == 0 {
            break;
        }
        total = total.saturating_add(count as u64);
        if total > MAX_AGENT_METADATA_BYTES {
            return Err(AgentError::State {
                path: path.into(),
                message: format!("file exceeds {MAX_AGENT_METADATA_BYTES} byte bound"),
            });
        }
        hasher.update(&buffer[..count]);
    }
    Ok(format!("sha256:{}", hex::encode(hasher.finalize())))
}

fn read_bounded_json<T: DeserializeOwned>(path: &Path) -> Result<T, AgentError> {
    let bytes = read_bounded_bytes(path)?;
    serde_json::from_slice(&bytes).map_err(|error| AgentError::State {
        path: path.into(),
        message: error.to_string(),
    })
}

fn reject_symlink(path: &Path) -> Result<(), AgentError> {
    let metadata = fs::symlink_metadata(path).map_err(|source| AgentError::Read {
        path: path.into(),
        source,
    })?;
    #[cfg(windows)]
    let is_reparse = {
        use std::os::windows::fs::MetadataExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
        metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    };
    #[cfg(not(windows))]
    let is_reparse = false;
    if metadata.file_type().is_symlink() || is_reparse {
        return Err(AgentError::State {
            path: path.into(),
            message: "symlink/reparse target is not an accepted repository surface".into(),
        });
    }
    Ok(())
}

fn reject_existing_components(root: &Path, path: &Path) -> Result<(), AgentError> {
    let relative = path.strip_prefix(root).map_err(|_| AgentError::State {
        path: path.into(),
        message: "path is outside repository root".into(),
    })?;
    let mut current = root.to_path_buf();
    for component in relative.components() {
        current.push(component.as_os_str());
        if current.exists() {
            reject_symlink(&current)?;
        }
    }
    Ok(())
}

fn all_providers() -> [AgentProvider; 5] {
    [
        AgentProvider::GenericAgentsMd,
        AgentProvider::Codex,
        AgentProvider::Claude,
        AgentProvider::Gemini,
        AgentProvider::Cursor,
    ]
}

fn canonical_provider_target(root: &Path, provider: &AgentProvider) -> PathBuf {
    match provider {
        AgentProvider::GenericAgentsMd | AgentProvider::Codex => root.join("AGENTS.md"),
        AgentProvider::Claude => root.join("CLAUDE.md"),
        AgentProvider::Gemini => root.join("GEMINI.md"),
        AgentProvider::Cursor => root.join(".cursor/rules/ai-cockpit.mdc"),
    }
}

fn resolve_provider_target(root: &Path, provider: &AgentProvider) -> Result<PathBuf, AgentError> {
    let canonical = canonical_provider_target(root, provider);
    if !matches!(provider, AgentProvider::Cursor) {
        return Ok(canonical);
    }

    let ownership_path = root
        .join(".ai/adapters")
        .join(format!("{}.json", provider_name(provider)));
    if ownership_path.exists() {
        reject_symlink(&ownership_path)?;
        let record = read_managed_record(&ownership_path)?;
        if record.provider != *provider
            || record.adapter_version != 1
            || record.mode != "managed-section"
            || record.repository_id.is_empty()
        {
            return Err(AgentError::State {
                path: ownership_path,
                message: "invalid Cursor adapter ownership record".into(),
            });
        }
        let target = root.join(&record.target);
        validate_cursor_target(root, &target)?;
        return Ok(target);
    }

    if canonical.exists() {
        return Ok(canonical);
    }

    let legacy = root.join(".cursor/rules/ai-cockpit.md");
    if legacy.exists() {
        reject_symlink(&legacy)?;
        let text = read_bounded_text(&legacy)?;
        if text.contains(ADAPTER_BEGIN_MARKER) || text.contains(ADAPTER_END_MARKER) {
            return Ok(legacy);
        }
    }
    Ok(canonical)
}

fn validate_cursor_target(root: &Path, target: &Path) -> Result<(), AgentError> {
    let relative = target.strip_prefix(root).map_err(|_| AgentError::State {
        path: target.into(),
        message: "Cursor adapter target escaped repository root".into(),
    })?;
    if relative.components().any(|component| {
        matches!(
            component,
            std::path::Component::Prefix(_)
                | std::path::Component::RootDir
                | std::path::Component::ParentDir
        )
    }) {
        return Err(AgentError::State {
            path: target.into(),
            message: "Cursor adapter target must be repository-relative".into(),
        });
    }
    let canonical = root.join(".cursor/rules/ai-cockpit.mdc");
    let legacy = root.join(".cursor/rules/ai-cockpit.md");
    if target != canonical && target != legacy {
        return Err(AgentError::State {
            path: target.into(),
            message: "Cursor adapter target is not a supported provider surface".into(),
        });
    }
    Ok(())
}

fn surface_is_discoverable(root: &Path, provider: &AgentProvider, target: &Path) -> bool {
    match provider {
        AgentProvider::Cursor => root.join(".cursor").is_dir() || target.is_file(),
        _ => target.is_file(),
    }
}

fn inspect_target(
    provider: &AgentProvider,
    target: PathBuf,
) -> Result<DetectionResult, AgentError> {
    let (state, current_digest, conflict) = if !target.exists() {
        ("not_installed".into(), None, None)
    } else {
        reject_symlink(&target)?;
        let bytes = read_bounded_bytes(&target)?;
        let text = String::from_utf8_lossy(&bytes);
        let begin_count = text.matches(ADAPTER_BEGIN_MARKER).count();
        let end_count = text.matches(ADAPTER_END_MARKER).count();
        let conflict = if begin_count > 1 || end_count > 1 {
            Some("duplicate managed adapter markers".into())
        } else if begin_count != end_count {
            Some("managed adapter markers are incomplete".into())
        } else {
            None
        };
        let state = if conflict.is_some() {
            "conflict"
        } else if begin_count == 1 {
            "installed"
        } else {
            "available"
        };
        let digest = if state == "installed" {
            managed_section(&text, &target)?.map(|section| sha256_bytes(section.as_bytes()))
        } else {
            Some(sha256_file(&target)?)
        };
        (state.into(), digest, conflict)
    };
    Ok(DetectionResult {
        provider: provider.clone(),
        target,
        state,
        current_digest,
        conflict,
    })
}

fn read_bounded_bytes(path: &Path) -> Result<Vec<u8>, AgentError> {
    reject_symlink(path)?;
    let mut file = File::open(path).map_err(|source| AgentError::Read {
        path: path.into(),
        source,
    })?;
    let mut bytes = Vec::new();
    Read::by_ref(&mut file)
        .take(MAX_AGENT_METADATA_BYTES.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|source| AgentError::Read {
            path: path.into(),
            source,
        })?;
    if bytes.len() as u64 > MAX_AGENT_METADATA_BYTES {
        return Err(AgentError::State {
            path: path.into(),
            message: format!("file exceeds {MAX_AGENT_METADATA_BYTES} byte bound"),
        });
    }
    Ok(bytes)
}

fn read_bounded_text(path: &Path) -> Result<String, AgentError> {
    let bytes = read_bounded_bytes(path)?;
    String::from_utf8(bytes).map_err(|_| AgentError::State {
        path: path.into(),
        message: "adapter target is not valid UTF-8".into(),
    })
}

pub fn managed_section<'a>(text: &'a str, path: &Path) -> Result<Option<&'a str>, AgentError> {
    let begins = text.match_indices(ADAPTER_BEGIN_MARKER).collect::<Vec<_>>();
    let ends = text.match_indices(ADAPTER_END_MARKER).collect::<Vec<_>>();
    if begins.len() > 1 || ends.len() > 1 {
        return Err(AgentError::State {
            path: path.into(),
            message: "duplicate managed adapter markers".into(),
        });
    }
    match (begins.first(), ends.first()) {
        (None, None) => Ok(None),
        (Some((begin, _)), Some((end, end_marker))) if begin < end => {
            let mut end = end + end_marker.len();
            if text.as_bytes().get(end) == Some(&b'\r') {
                end += 1;
            }
            if text.as_bytes().get(end) == Some(&b'\n') {
                end += 1;
            }
            Ok(Some(&text[*begin..end]))
        }
        _ => Err(AgentError::State {
            path: path.into(),
            message: "managed adapter markers are incomplete".into(),
        }),
    }
}

fn managed_block(provider: &AgentProvider, repository_id: &str) -> String {
    format!(
        "<!-- AI_COCKPIT_ADAPTER_BEGIN provider={} adapterVersion=1 repositoryId={} -->\n\nThis repository is attached to AI Cockpit.\n\nCanonical interface: `.ai/agent-interface.json`.\nRead .ai/README.md before acting; consult .ai/glossary.md for repository-local vocabulary.\n\nBefore repository operations, run `ai-cockpit agent first-start --repo <path>` and follow the authoritative procedure in `docs/reference/agent-first-start.md`.\n\nUse the installed shared Rust Runtime as the repository-governance interface. Every repository-bound command must include an explicit `--repo <path>`. Runtime output is authoritative for action admission; this file and the Agent do not create authorization. Do not infer AI Cockpit state from this file. Query the Runtime for current governance state.\n\nInstallation manages only this owned section and its ownership record. Never edit global Agent or MCP configuration, secrets, or credentials, or copy V1 runtime code, Python modules, Make commands, installers, or schemas into this repository.\n\n{}\n",
        provider_name(provider),
        repository_id,
        ADAPTER_END_MARKER
    )
}

fn agent_first_start_body() -> &'static str {
    AGENT_FIRST_START_DOCUMENT
        .split_once("\n---\n")
        .map(|(_, body)| body.trim())
        .unwrap_or(AGENT_FIRST_START_DOCUMENT.trim())
}

fn provider_name(provider: &AgentProvider) -> &'static str {
    match provider {
        AgentProvider::GenericAgentsMd => "generic-agents-md",
        AgentProvider::Codex => "codex",
        AgentProvider::Claude => "claude",
        AgentProvider::Gemini => "gemini",
        AgentProvider::Cursor => "cursor",
    }
}

fn managed_section_provider(section: &str) -> Option<&str> {
    let header = section.lines().next()?;
    let value = header.strip_prefix("<!-- AI_COCKPIT_ADAPTER_BEGIN ")?;
    value
        .split_whitespace()
        .find_map(|part| part.strip_prefix("provider="))
}

fn managed_section_repository_id(section: &str) -> Option<&str> {
    let header = section.lines().next()?;
    let value = header.strip_prefix("<!-- AI_COCKPIT_ADAPTER_BEGIN ")?;
    value
        .split_whitespace()
        .find_map(|part| part.strip_prefix("repositoryId="))
}

fn relative_target(root: &Path, target: &Path) -> Result<String, AgentError> {
    target
        .strip_prefix(root)
        .map(|path| path.to_string_lossy().replace('\\', "/"))
        .map_err(|_| AgentError::State {
            path: target.into(),
            message: "adapter target escaped repository root".into(),
        })
}

fn sha256_bytes(bytes: &[u8]) -> String {
    format!("sha256:{}", hex::encode(Sha256::digest(bytes)))
}

fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), AgentError> {
    if path.exists() {
        reject_symlink(path)?;
    }
    let parent = path.parent().ok_or_else(|| AgentError::State {
        path: path.into(),
        message: "adapter path has no parent".into(),
    })?;
    if let Some(root) = path
        .ancestors()
        .find(|candidate| candidate.join(".ai").is_dir())
    {
        reject_existing_components(root, parent)?;
    }
    fs::create_dir_all(parent).map_err(|source| AgentError::Read {
        path: parent.into(),
        source,
    })?;
    reject_symlink(parent)?;
    let mut temporary = NamedTempFile::new_in(parent).map_err(|source| AgentError::Read {
        path: parent.into(),
        source,
    })?;
    temporary
        .write_all(bytes)
        .and_then(|_| temporary.as_file().sync_all())
        .map_err(|source| AgentError::Read {
            path: parent.into(),
            source,
        })?;
    let temporary_path = temporary.into_temp_path();
    replace_file(temporary_path.as_ref(), path)?;
    Ok(())
}

#[cfg(unix)]
fn replace_file(temporary: &Path, destination: &Path) -> Result<(), AgentError> {
    fs::rename(temporary, destination).map_err(|source| AgentError::Read {
        path: destination.into(),
        source,
    })
}

#[cfg(windows)]
fn replace_file(temporary: &Path, destination: &Path) -> Result<(), AgentError> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
    };
    let source = temporary
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect::<Vec<_>>();
    let destination_path = destination.to_path_buf();
    let destination = destination
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect::<Vec<_>>();
    let result = unsafe {
        MoveFileExW(
            source.as_ptr(),
            destination.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    };
    if result == 0 {
        Err(AgentError::Read {
            path: destination_path,
            source: io::Error::last_os_error(),
        })
    } else {
        Ok(())
    }
}

pub mod superseded_review;

pub mod github_rule_observation;
pub mod hosted_review_api;

#[cfg(test)]
mod adapter_install_interruption_tests {
    use super::*;

    #[test]
    fn subprocess_exit_after_adapter_publication_leaves_an_exact_resume() {
        const FIXTURE: &str = "COCKPIT_TEST_ADAPTER_INSTALL_INTERRUPTION_ROOT";
        const INTERRUPTED: i32 = 75;
        if let Some(path) = std::env::var_os(FIXTURE) {
            install_adapter_with_publication_hook(
                &PathBuf::from(path),
                AgentProvider::Codex,
                || {
                    std::process::exit(INTERRUPTED);
                },
            )
            .expect("interrupt only after publishing the adapter target");
            panic!("subprocess unexpectedly completed the installation");
        }
        let fixture = tempfile::tempdir().unwrap();
        let primary = fixture.path().join("primary");
        let linked = fixture.path().join("linked");
        fs::create_dir(&primary).unwrap();
        #[derive(Clone, Copy)]
        enum GitStage {
            Init,
            Commit,
            WorktreeAdd,
            AddAll,
            ListFiles,
        }
        impl GitStage {
            fn code(self) -> &'static str {
                match self {
                    Self::Init => "init",
                    Self::Commit => "commit",
                    Self::WorktreeAdd => "worktree_add",
                    Self::AddAll => "add_all",
                    Self::ListFiles => "list_files",
                }
            }
        }
        let git = |stage: GitStage, root: &Path, arguments: &[&str]| {
            let output = Command::new("git")
                .args(arguments)
                .current_dir(root)
                .output()
                .unwrap();
            #[cfg(windows)]
            let note = if matches!(stage, GitStage::WorktreeAdd)
                && output.status.code() == Some(128)
                && let ["worktree", "add", "-qb", "linked", operand] = arguments
            {
                worktree_failure_note(root, Path::new(operand), &output.stderr)
            } else {
                String::new()
            };
            #[cfg(not(windows))]
            let note = "";
            assert!(
                output.status.success(),
                "cockpit_adapter_fixture_git stage={} rc={}\n{}{}",
                stage.code(),
                output
                    .status
                    .code()
                    .map_or_else(|| "none".to_owned(), |code| code.to_string()),
                note,
                String::from_utf8_lossy(&output.stderr)
            );
            String::from_utf8(output.stdout).unwrap()
        };
        git(GitStage::Init, &primary, INIT_ARGS);
        git(GitStage::Commit, &primary, COMMIT_ARGS);
        git(
            GitStage::WorktreeAdd,
            &primary,
            &["worktree", "add", "-qb", "linked", linked.to_str().unwrap()],
        );
        let root = linked.as_path();
        let ai = root.join(".ai");
        fs::create_dir(&ai).unwrap();
        let id = cockpit_core::Digest::sha256_bytes(b"synthetic adapter installation");
        fs::write(
            ai.join("cockpit.toml"),
            format!("protocol_version = 1\nrepository_id = \"{id}\"\n"),
        )
        .unwrap();
        fs::write(
            ai.join("agent-interface.json"),
            serde_json::to_vec(&json!({
                "schemaVersion": 1, "protocolVersion": 1, "repositorySchemaVersion": 1,
                "interfaceVersion": 1, "repositoryId": id,
                "rootBinding": {"type":"manifest-parent"}, "capabilities":["status"],
                "interfaces":{"cli":{"available":true}, "mcp":{"available":false}},
                "adapter":{"required":false}, "adapterState":"unconfigured",
            }))
            .unwrap(),
        )
        .unwrap();
        let target = root.join("AGENTS.md");
        fs::write(&target, b"immutable owner guidance\n").unwrap();
        let child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "adapter_install_interruption_tests::subprocess_exit_after_adapter_publication_leaves_an_exact_resume",
            ])
            .env(FIXTURE, root).output().unwrap();
        assert_eq!(
            child.status.code(),
            Some(INTERRUPTED),
            "{}\n{}",
            String::from_utf8_lossy(&child.stdout),
            String::from_utf8_lossy(&child.stderr)
        );
        let installed = fs::read(&target).unwrap();
        assert!(installed.starts_with(b"immutable owner guidance\n"));
        assert!(String::from_utf8_lossy(&installed).contains(ADAPTER_BEGIN_MARKER));
        let git_dir = adapter_install_git_dir(root).unwrap();
        let primary_git_dir = adapter_install_git_dir(&primary).unwrap();
        let pending_path = pending_adapter_path(&git_dir, &AgentProvider::Codex);
        assert_ne!(git_dir, primary_git_dir);
        assert!(pending_path.is_file());
        assert!(!pending_adapter_path(&primary_git_dir, &AgentProvider::Codex).exists());
        git(GitStage::AddAll, root, &["add", "-A"]);
        assert!(!git(GitStage::ListFiles, root, &["ls-files"]).contains("install-pending"));
        assert!(!ai.join("adapters/codex.json").exists());
        let receipt = install_adapter(root, AgentProvider::Codex).unwrap();
        assert_eq!(fs::read(&target).unwrap(), installed);
        assert!(receipt.ownership_path.is_file());
        assert!(!pending_path.exists());
        assert_eq!(
            install_adapter(root, AgentProvider::Codex).unwrap(),
            receipt
        );
    }

    const INIT_ARGS: &[&str] = &["init", "-q"];
    const COMMIT_ARGS: &[&str] = &[
        "-c",
        "user.name=Synthetic",
        "-c",
        "user.email=synthetic@example.invalid",
        "commit",
        "--allow-empty",
        "-qm",
        "fixture",
    ];

    #[cfg(windows)]
    fn worktree_failure_note(primary: &Path, linked: &Path, stderr: &[u8]) -> String {
        use std::os::windows::ffi::OsStrExt;
        use std::path::{Component, Prefix};

        let kind = match linked.components().next() {
            Some(Component::Prefix(prefix)) => match prefix.kind() {
                Prefix::Disk(_) if linked.is_absolute() => "dos",
                Prefix::VerbatimDisk(_) if linked.is_absolute() => "verbatim",
                _ => "other",
            },
            _ => "other",
        };
        let length = match linked.as_os_str().encode_wide().count() {
            0..248 => "lt248",
            248..260 => "from248",
            _ => "ge260",
        };
        let presence = |candidate: &Path| match fs::symlink_metadata(candidate) {
            Ok(_) => "present",
            Err(error) if error.kind() == io::ErrorKind::NotFound => "absent",
            Err(_) => "unknown",
        };
        let destination = presence(linked);
        let admin = presence(&primary.join(".git").join("worktrees").join("linked"));
        let reason = worktree_error_family(stderr);
        format!(
            "cockpit_adapter_fixture_worktree kind={kind} length={length} destination={destination} admin={admin} family={reason}\n"
        )
    }

    #[cfg(windows)]
    fn worktree_error_family(stderr: &[u8]) -> &'static str {
        if stderr.len() > 4096 {
            return "unknown";
        }
        let Ok(stderr) = std::str::from_utf8(stderr) else {
            return "unknown";
        };
        let mut lines = stderr.lines().filter(|line| !line.is_empty());
        let Some(first) = lines.next() else {
            return "unknown";
        };
        if first.chars().any(char::is_control)
            || lines.any(|line| {
                let line = line.trim_start();
                line.starts_with("fatal:") || line.starts_with("error:")
            })
        {
            return "unknown";
        }
        if first == "fatal: not a valid object name: 'HEAD'"
            || first == "fatal: invalid reference: HEAD"
        {
            return "head_object";
        }
        if first == "fatal: a branch named 'linked' already exists"
            || first
                .strip_prefix("fatal: 'linked' is already checked out at ")
                .is_some_and(|path| !path.is_empty())
        {
            return "branch_conflict";
        }
        let path_error = [
            "fatal: cannot mkdir ",
            "fatal: could not create leading directories of ",
            "fatal: cannot create directory at ",
            "error: unable to create file ",
        ]
        .iter()
        .any(|prefix| {
            first
                .strip_prefix(prefix)
                .is_some_and(|path| !path.is_empty())
        });
        if path_error
            && (first.ends_with(": Filename too long") || first.ends_with(": File name too long"))
        {
            "path_too_long"
        } else if path_error && first.ends_with(": Invalid argument") {
            "path_argument"
        } else if path_error && first.ends_with(": Permission denied") {
            "permission"
        } else if path_error {
            "path_other"
        } else {
            "unknown"
        }
    }

    #[cfg(windows)]
    #[test]
    fn worktree_failure_family_allows_only_known_complete_cuts() {
        for (body, expected) in [
            (
                "fatal: cannot mkdir 'synthetic': Invalid argument\r\n",
                "path_argument",
            ),
            (
                "fatal: could not create leading directories of 'synthetic': Filename too long\n",
                "path_too_long",
            ),
            (
                "error: unable to create file synthetic: Permission denied\n",
                "permission",
            ),
            ("fatal: invalid reference: HEAD\n", "head_object"),
            (
                "fatal: a branch named 'linked' already exists\n",
                "branch_conflict",
            ),
            (
                "fatal: cannot mkdir 'synthetic': Invalid argument\nfatal: foreign\n",
                "unknown",
            ),
            ("message mentioning Invalid argument\n", "unknown"),
            ("fatal: foreign: Filename too long\n", "unknown"),
        ] {
            assert_eq!(worktree_error_family(body.as_bytes()), expected);
        }
        assert_eq!(worktree_error_family(&[0xff]), "unknown");
        assert_eq!(worktree_error_family(&[b'a'; 4097]), "unknown");
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "Private test-only comparison of one Git worktree destination operand"]
    fn relative_linked_operand_reaches_same_sibling_and_implicit_head() {
        let fixture = tempfile::tempdir().unwrap();
        let primary = fixture.path().join("primary");
        let linked = fixture.path().join("linked");
        fs::create_dir(&primary).unwrap();

        let git = |cwd: &Path, arguments: &[&str]| {
            let output = Command::new("git")
                .args(arguments)
                .current_dir(cwd)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "comparison Git command returned nonzero"
            );
            String::from_utf8(output.stdout).unwrap()
        };
        git(&primary, INIT_ARGS);
        git(&primary, COMMIT_ARGS);
        git(&primary, &["worktree", "add", "-qb", "linked", "../linked"]);

        let root = fixture.path().canonicalize().unwrap();
        let expected = root.join("linked");
        assert_eq!(linked.canonicalize().unwrap(), expected);
        let reported = git(&linked, &["rev-parse", "--show-toplevel"]);
        assert_eq!(
            Path::new(reported.trim_end_matches(['\r', '\n']))
                .canonicalize()
                .unwrap(),
            expected
        );
        assert_eq!(
            git(&linked, &["rev-parse", "--verify", "HEAD^{commit}"]),
            git(&primary, &["rev-parse", "--verify", "HEAD^{commit}"]),
        );
        assert_eq!(
            git(&linked, &["symbolic-ref", "--short", "HEAD"]).trim_end_matches(['\r', '\n']),
            "linked"
        );
    }
}
