use super::{
    AgentError, OutcomeDeliveryProgress, OutcomeDeliveryReport, OutcomeDispatchOrigin,
    OutcomeMessageHost, load_outcome_delivery_progress, outcome_delivery_progress_path,
    outcome_dispatch_digest_equal, read_bounded_json, reject_existing_components, reject_symlink,
};
use cockpit_core::Digest;
use cockpit_git::GitRepository;
use cockpit_protocol::OutcomeDelivery;
use serde::{Deserialize, Serialize};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use tempfile::NamedTempFile;

#[path = "outcome_dispatch_journal_rule.rs"]
mod rule;
pub(super) use rule::{
    outcome_confirmed_receipt_matches, outcome_progress_binding_matches,
    outcome_receipt_binding_matches, outcome_receipt_record_step, outcome_receipt_segment_index,
};
use rule::{
    outcome_dispatch_journal_valid, outcome_dispatch_start_allowed, outcome_dispatch_step,
    outcome_next_segment, outcome_pending_after_confirmation, outcome_pending_matches_next,
};

enum DispatchStep {
    Complete,
    ObservePending,
    StartNext,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PendingSegment {
    part: u32,
    digest: Digest,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Journal {
    schema_version: u32,
    progress: OutcomeDeliveryProgress,
    pending: Option<PendingSegment>,
    #[serde(default)]
    legacy_suffix_unknown: bool,
}

impl Journal {
    fn new(delivery: &OutcomeDelivery) -> Self {
        Self {
            schema_version: 1,
            progress: OutcomeDeliveryProgress::new(delivery),
            pending: None,
            legacy_suffix_unknown: false,
        }
    }

    fn next_pending(&self, delivery: &OutcomeDelivery) -> Option<PendingSegment> {
        outcome_next_segment!(delivery.segments, self.progress.confirmed).map(|segment| {
            PendingSegment {
                part: segment.part,
                digest: segment.body_digest.clone(),
            }
        })
    }

    fn validate(&self, delivery: &OutcomeDelivery, path: &Path) -> Result<(), AgentError> {
        self.progress.validate_for(delivery)?;
        if !outcome_dispatch_journal_valid!(
            self.schema_version,
            self.pending.as_ref(),
            self.next_pending(delivery).as_ref(),
            outcome_dispatch_digest_equal
        ) {
            return Err(state_error(
                path,
                "stored Outcome dispatch does not bind the next exact segment",
            ));
        }
        Ok(())
    }
}

pub(super) struct DispatchResult {
    pub(super) report: OutcomeDeliveryReport,
    pub(super) detail: Option<String>,
}

pub(super) fn dispatch(
    root: &Path,
    delivery: &OutcomeDelivery,
    supplied_progress: Option<&OutcomeDeliveryProgress>,
    host: &mut impl OutcomeMessageHost,
    origin: OutcomeDispatchOrigin,
) -> Result<DispatchResult, AgentError> {
    let legacy = outcome_delivery_progress_path(root, &delivery.work_item_id);
    let common = GitRepository::observe_worktree_common_dir(root)
        .map_err(|error| AgentError::Git(error.to_string()))?;
    let directory = common.join("cockpit-outcome-dispatch-v1");
    reject_existing_components(&common, &directory)?;
    if origin == OutcomeDispatchOrigin::UnknownArchiveHistory && !directory.exists() {
        reject_existing_components(root, &legacy)?;
        if !legacy.exists() {
            return Ok(project_unknown_origin(delivery));
        }
    }
    match fs::create_dir(&directory) {
        Ok(()) => {
            #[cfg(unix)]
            File::open(&common)
                .and_then(|file| file.sync_all())
                .map_err(|source| read_error(&common, source))?;
        }
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => (),
        Err(error) => return Err(read_error(&directory, error)),
    }
    reject_existing_components(&common, &directory)?;
    let storage_key = Digest::sha256_bytes(delivery.delivery_id.as_str().as_bytes());
    let key = storage_key
        .as_str()
        .strip_prefix("sha256:")
        .expect("generated SHA-256");
    let path = directory.join(format!("{key}.dispatch.json"));
    let _guard = take_lock(&directory.join(format!("{key}.dispatch.lock")))?;
    let (mut journal, needs_initial_persist) = match read_journal(&path)? {
        Some(journal) => (journal, false),
        None => {
            reject_existing_components(root, &legacy)?;
            let Some(journal) = bootstrap(delivery, &legacy, supplied_progress, origin)? else {
                return Ok(project_unknown_origin(delivery));
            };
            (journal, true)
        }
    };
    journal.validate(delivery, &path)?;
    if needs_initial_persist
        && (journal.pending.is_some() || !journal.progress.confirmed.is_empty())
    {
        persist(&path, &journal)?;
    }
    loop {
        let next = journal.next_pending(delivery);
        match outcome_dispatch_step!(next.as_ref() => journal.pending.as_ref(), origin, journal.legacy_suffix_unknown)
        {
            DispatchStep::Complete => return Ok(project(delivery, journal, None)),
            DispatchStep::ObservePending => {
                let segment = &delivery.segments[journal.progress.confirmed.len()];
                match host.reconcile_message(segment) {
                    Ok(Some(receipt)) if receipt.accepted == Some(true) => {
                        if let Err(error) = journal.progress.record(delivery, segment, receipt) {
                            return Ok(project(delivery, journal, Some(error.to_string())));
                        }
                        journal.pending = outcome_pending_after_confirmation!(
                            origin,
                            journal.legacy_suffix_unknown,
                            journal.next_pending(delivery)
                        );
                        persist(&path, &journal)?;
                    }
                    Ok(_) => return Ok(project(delivery, journal, None)),
                    Err(error) => return Ok(project(delivery, journal, Some(error.to_string()))),
                }
            }
            DispatchStep::StartNext => {
                journal.pending = next;
                persist(&path, &journal)?;
                let segment = &delivery.segments[journal.progress.confirmed.len()];
                match host.send_message(segment) {
                    Ok(receipt) if receipt.accepted == Some(true) => {
                        if let Err(error) = journal.progress.record(delivery, segment, receipt) {
                            return Ok(project(delivery, journal, Some(error.to_string())));
                        }
                        journal.pending = None;
                        persist(&path, &journal)?;
                    }
                    Ok(_) => return Ok(project(delivery, journal, None)),
                    Err(error) => return Ok(project(delivery, journal, Some(error.to_string()))),
                }
            }
        }
    }
}

fn bootstrap(
    delivery: &OutcomeDelivery,
    legacy: &Path,
    supplied: Option<&OutcomeDeliveryProgress>,
    origin: OutcomeDispatchOrigin,
) -> Result<Option<Journal>, AgentError> {
    let mut journal = Journal::new(delivery);
    if let Some(old) = load_outcome_delivery_progress(legacy)? {
        old.validate_for(delivery)?;
        journal.progress = old;
        journal.pending = journal.next_pending(delivery);
        journal.legacy_suffix_unknown = true;
    } else if origin == OutcomeDispatchOrigin::UnknownArchiveHistory {
        return Ok(None);
    } else if let Some(supplied) = supplied {
        supplied.validate_for(delivery)?;
    }
    Ok(Some(journal))
}

fn project_unknown_origin(delivery: &OutcomeDelivery) -> DispatchResult {
    let message =
        "The archive does not establish whether external Outcome delivery already happened.";
    let mut projected = project(delivery, Journal::new(delivery), Some(message.into()));
    projected.report.next_action = format!(
        "{message} Use the full local Outcome handoff; no external dispatch is safe without an exact prior record."
    );
    projected
}

fn project(delivery: &OutcomeDelivery, journal: Journal, detail: Option<String>) -> DispatchResult {
    let complete = journal.progress.confirmed.len() == delivery.segments.len();
    let displayed = complete
        && journal
            .progress
            .confirmed
            .iter()
            .all(|entry| entry.displayed == Some(true));
    let (delivery_state, host_confirmation, next_action) = if displayed {
        (
            "display_confirmed",
            "display_confirmed",
            "The host confirmed display; this does not prove that a person read or approved the Outcome.",
        )
    } else if complete {
        (
            "host_accepted",
            "accepted",
            "The host accepted the Outcome; this does not prove display or human approval.",
        )
    } else {
        (
            "delivery_pending",
            "unknown",
            "Use the full local Outcome handoff or check the host for the exact pending segment. Do not resend or archive again while host acceptance is unknown.",
        )
    };
    DispatchResult {
        report: OutcomeDeliveryReport {
            delivery_id: delivery.delivery_id.to_string(),
            work_item_id: delivery.work_item_id.clone(),
            sent_parts: journal.progress.confirmed.len(),
            total_parts: delivery.segments.len(),
            complete,
            delivery_state: delivery_state.into(),
            host_confirmation: host_confirmation.into(),
            duplicate_risk: false,
            progress: journal.progress,
            next_action: next_action.into(),
        },
        detail,
    }
}

fn read_journal(path: &Path) -> Result<Option<Journal>, AgentError> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() => {
            reject_symlink(path)?;
            read_bounded_json(path).map(Some)
        }
        Ok(_) => Err(state_error(
            path,
            "Outcome dispatch state must be a regular file",
        )),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(read_error(path, error)),
    }
}

fn persist(path: &Path, journal: &Journal) -> Result<(), AgentError> {
    let directory = path.parent().expect("Outcome journal has a parent");
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() => reject_symlink(path)?,
        Ok(_) => {
            return Err(state_error(
                path,
                "Outcome dispatch state must be a regular file",
            ));
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => (),
        Err(error) => return Err(read_error(path, error)),
    }
    let mut temporary =
        NamedTempFile::new_in(directory).map_err(|source| read_error(path, source))?;
    serde_json::to_writer(&mut temporary, journal)
        .map_err(|_| state_error(path, "could not encode Outcome dispatch state"))?;
    if temporary
        .as_file()
        .metadata()
        .map_err(|source| read_error(path, source))?
        .len()
        >= super::MAX_AGENT_METADATA_BYTES
    {
        return Err(state_error(
            path,
            "Outcome dispatch state exceeds its bounded size",
        ));
    }
    temporary
        .write_all(b"\n")
        .and_then(|()| temporary.as_file().sync_all())
        .map_err(|source| read_error(path, source))?;
    temporary
        .persist(path)
        .map_err(|error| read_error(path, error.error))?;
    #[cfg(unix)]
    File::open(directory)
        .and_then(|file| file.sync_all())
        .map_err(|source| read_error(directory, source))?;
    Ok(())
}

fn take_lock(path: &Path) -> Result<File, AgentError> {
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let lock = options
        .open(path)
        .map_err(|source| read_error(path, source))?;
    reject_symlink(path)?;
    if !lock
        .metadata()
        .map_err(|source| read_error(path, source))?
        .is_file()
    {
        return Err(state_error(
            path,
            "Outcome dispatch lock must be a regular file",
        ));
    }
    match lock.try_lock() {
        Ok(()) => Ok(lock),
        Err(std::fs::TryLockError::WouldBlock) => Err(state_error(
            path,
            "this Outcome delivery is already being checked; use its local handoff and do not resend",
        )),
        Err(std::fs::TryLockError::Error(source)) => Err(read_error(path, source)),
    }
}

fn read_error(path: &Path, source: io::Error) -> AgentError {
    AgentError::Read {
        path: path.to_path_buf(),
        source,
    }
}

fn state_error(path: &Path, message: &str) -> AgentError {
    AgentError::State {
        path: PathBuf::from(path),
        message: message.into(),
    }
}
