mod discovery;
pub mod hosted_handoff;
mod page_visit_rule;
mod pending;
mod presentation;
use page_visit_rule::{
    PageVisit, cleanup_observation_page_visit, cleanup_scan_may_read_locked_namespace,
};
use presentation::CleanupReasonText;

use crate::resource_lifecycle::cleanup_observation::BoundCleanupObservation;
use cockpit_protocol::{RuntimeContext, TaskAuthorizationCaller};
use discovery::{DiscoveryStore, Lane};
use serde::Serialize;
use std::path::Path;
use std::time::{Duration, Instant};

const SCAN_BUDGET: Duration = Duration::from_secs(2);

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
enum ScanState {
    AlreadyChecking,
    LocalScanUnavailable,
    LocalScanIncomplete,
    PendingConfirmation,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
enum NetworkObservation {
    NotAttempted,
    ReadOnlyAttempted,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct CleanupRecheckReport {
    state: ScanState,
    network_observation: NetworkObservation,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<LocalScanReason>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason_text: Option<CleanupReasonText>,
    items: Vec<CleanupRecheckItem>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
enum LocalScanReason {
    AnotherCleanupScanOwnsTheLock,
    CleanupObservationBudgetExhausted,
    CandidateObservationDeferred,
    CleanupScanCouldNotReadRepository,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct CleanupRecheckItem {
    work_item_id: String,
    recorded_cleanup: String,
    confirmation: &'static str,
    remote_confirmation: Option<pending::Confirmation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    local_observation_reason: Option<LocalObservationReason>,
    #[serde(skip_serializing_if = "Option::is_none")]
    local_observation_reason_text: Option<CleanupReasonText>,
    safe_actions: Vec<String>,
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
enum LocalObservationReason {
    AwaitingRetainedReceipt,
    LocalBindingBlocked,
    OrdinaryCleanupOriginalAuthorityUnavailable,
    OrdinaryCleanupCloseoutUnconfirmed,
    OrdinaryCleanupIdentityUnconfirmed,
    OrdinaryCleanupResourcesStillPresent,
    OrdinaryCleanupWriterBusy,
    OrdinaryCleanupReceiptNotRecorded,
    OrdinaryCleanupObservationBudgetExhausted,
}

fn ordinary_cleanup_hold_reason(error: &super::ObserverError) -> LocalObservationReason {
    use LocalObservationReason::*;
    match error {
        super::ObserverError::State { message, .. } => match message.as_str() {
            "ordinary_cleanup_original_authority_unavailable" => {
                OrdinaryCleanupOriginalAuthorityUnavailable
            }
            "ordinary_cleanup_closeout_unconfirmed" => OrdinaryCleanupCloseoutUnconfirmed,
            "ordinary_cleanup_identity_unconfirmed" => OrdinaryCleanupIdentityUnconfirmed,
            "ordinary_cleanup_resources_still_present" => OrdinaryCleanupResourcesStillPresent,
            "optional_cleanup_observation_writer_busy" => OrdinaryCleanupWriterBusy,
            _ => OrdinaryCleanupReceiptNotRecorded,
        },
        _ => OrdinaryCleanupReceiptNotRecorded,
    }
}

#[derive(Clone, Copy)]
enum CleanupCandidate {
    Other,
    OrdinaryClosed,
    ResourceBound,
    AwaitingFirstReceipt,
}

impl CleanupCandidate {
    fn blocked_reason(self) -> Option<LocalObservationReason> {
        match self {
            Self::Other | Self::OrdinaryClosed => None,
            Self::ResourceBound | Self::AwaitingFirstReceipt => {
                Some(LocalObservationReason::LocalBindingBlocked)
            }
        }
    }
}

enum BindingHold {
    AwaitingFirstReceipt,
    Unconfirmed,
}

fn scan_page<T>(ids: Vec<T>, mut visit: impl FnMut(T) -> PageVisit) -> bool {
    let mut ids = ids.into_iter().peekable();
    let mut deferred = false;
    while let Some(id) = ids.next() {
        match visit(id) {
            PageVisit::Continue => {}
            PageVisit::Defer => deferred = true,
            PageVisit::Attempted => return deferred || ids.peek().is_some(),
            PageVisit::Stop => return true,
        }
    }
    deferred
}

pub(crate) fn cleanup_observation_trace(phase: &str, edge: &str, elapsed: Duration) {
    if std::env::var_os("COCKPIT_TEST_CLEANUP_OBSERVATION_TRACE").as_deref()
        == Some(std::ffi::OsStr::new("1"))
    {
        let _ = std::io::Write::write_fmt(
            &mut std::io::stderr().lock(),
            format_args!(
                "COCKPIT_CLEANUP_TRACE:{phase}:{edge}:{}\n",
                elapsed.as_millis()
            ),
        );
    }
}

pub(super) fn observe_local_cleanup_in_worker(
    root: &Path,
    runtime: &RuntimeContext,
) -> Option<CleanupRecheckReport> {
    const WORKER_OBSERVATION_BUDGET: Duration =
        Duration::from_secs(if cfg!(windows) { 8 } else { 3 });
    scan_cleanup(
        root,
        "",
        runtime,
        None,
        cockpit_core::ActiveWorkItemSummaryState::Checkpointed.as_str(),
        Instant::now() + WORKER_OBSERVATION_BUDGET,
        None,
    )
}

pub(super) fn observe_bound_provider_cleanup_in_worker(
    root: &Path,
    request: &cockpit_protocol::CleanupWorkerRequest,
    runtime: &RuntimeContext,
) -> Option<CleanupRecheckReport> {
    const PROVIDER_WORKER_BUDGET: Duration = Duration::from_secs(5);
    scan_cleanup(
        root,
        &request.current_work_item,
        runtime,
        request.caller.as_ref(),
        cockpit_core::ActiveWorkItemSummaryState::Checkpointed.as_str(),
        Instant::now() + PROVIDER_WORKER_BUDGET,
        Some(&|git, bound, budget| {
            git.observe_bound_remote_branch_with_timeout(
                &bound.remote,
                &bound.fetch_url,
                &bound.subject.full_ref,
                budget,
            )
        }),
    )
}

#[cfg(test)]
pub(super) fn after_prepared_start_with(
    root: &Path,
    current_work_item: &str,
    runtime: &RuntimeContext,
    caller: Option<&TaskAuthorizationCaller>,
    state: &str,
    observe: impl Fn(
        &cockpit_git::GitRepository,
        &BoundCleanupObservation,
        Duration,
    ) -> cockpit_git::RemoteBranchObservation,
) -> Option<CleanupRecheckReport> {
    after_prepared_start_before(
        root,
        current_work_item,
        runtime,
        caller,
        state,
        Instant::now() + SCAN_BUDGET,
        observe,
    )
}

#[cfg(test)]
pub(super) fn after_prepared_start_before(
    root: &Path,
    current_work_item: &str,
    runtime: &RuntimeContext,
    caller: Option<&TaskAuthorizationCaller>,
    state: &str,
    deadline: Instant,
    observe: impl Fn(
        &cockpit_git::GitRepository,
        &BoundCleanupObservation,
        Duration,
    ) -> cockpit_git::RemoteBranchObservation,
) -> Option<CleanupRecheckReport> {
    scan_cleanup(
        root,
        current_work_item,
        runtime,
        caller,
        state,
        deadline,
        Some(&observe),
    )
}

type RemoteObserver<'a> = &'a dyn Fn(
    &cockpit_git::GitRepository,
    &BoundCleanupObservation,
    Duration,
) -> cockpit_git::RemoteBranchObservation;

fn scan_cleanup(
    root: &Path,
    current_work_item: &str,
    runtime: &RuntimeContext,
    caller: Option<&TaskAuthorizationCaller>,
    state: &str,
    deadline: Instant,
    observe: Option<RemoteObserver<'_>>,
) -> Option<CleanupRecheckReport> {
    let scan = || {
        let Ok(layout) = super::status_projection::discover_worktree_layout(root) else {
            return Some(unavailable(deadline));
        };
        let primary = &layout.primary;
        let directory = primary.join(".ai/work-items/archive");
        match directory.symlink_metadata() {
            Ok(metadata) if metadata.file_type().is_dir() => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return None,
            _ => return Some(unavailable(deadline)),
        }
        let Ok(git) = cockpit_git::GitRepository::discover(primary) else {
            return Some(unavailable(deadline));
        };
        if !git.matches_worktree_root(primary) {
            return Some(unavailable(deadline));
        }
        let Ok(common_dir) = cockpit_git::GitRepository::observe_worktree_common_dir(primary)
        else {
            return Some(unavailable(deadline));
        };
        let _scan = match try_common_scan_lock(&common_dir) {
            Ok(Some(lock)) => lock,
            Ok(None) => {
                return Some(CleanupRecheckReport {
                    state: ScanState::AlreadyChecking,
                    network_observation: NetworkObservation::NotAttempted,
                    reason: Some(LocalScanReason::AnotherCleanupScanOwnsTheLock),
                    reason_text: Some(LocalScanReason::AnotherCleanupScanOwnsTheLock.text()),
                    items: Vec::new(),
                });
            }
            Err(()) => return Some(unavailable(deadline)),
        };
        let observed_common_dir = cockpit_git::GitRepository::observe_worktree_common_dir(primary);
        if !cleanup_scan_may_read_locked_namespace!(
            observed_common_dir.as_deref(),
            common_dir.as_path(),
            Instant::now(),
            deadline,
            |current: &Path, locked: &Path| current == locked
        ) {
            return Some(unavailable(deadline));
        }
        let Some(store) = pending::PendingStore::open(&common_dir) else {
            return Some(unavailable(deadline));
        };
        let Ok(live) = DiscoveryStore::open(&common_dir, Lane::Live) else {
            return Some(unavailable(deadline));
        };
        let Ok(backfill) = DiscoveryStore::open(&common_dir, Lane::Backfill) else {
            return Some(unavailable(deadline));
        };
        let Ok(prefer_live) = store.rotate_discovery_lane() else {
            return Some(unavailable(deadline));
        };
        let (first, alternate) = if prefer_live {
            (&live, &backfill)
        } else {
            (&backfill, &live)
        };
        let Ok(first_page) = first.next_page() else {
            return Some(unavailable(deadline));
        };
        let (candidate_store, hints) = if first_page.is_empty() {
            let Ok(other_page) = alternate.next_page() else {
                return Some(unavailable(deadline));
            };
            (alternate, other_page)
        } else {
            (first, first_page)
        };
        let indexed_head_is_current = cockpit_git::with_read_only_observation(|| {
            let head = git.committed_head_bounded()?;
            Ok::<_, cockpit_git::GitError>(
                matches!(backfill.snapshot(), Ok(Some(indexed)) if indexed == head),
            )
        })
        .unwrap_or(false);
        let mut deferred = !indexed_head_is_current;
        let mut items = Vec::new();
        let context = CleanupObservationContext {
            primary,
            runtime,
            caller,
            git: &git,
        };
        let mut network_attempted = false;
        deferred |= scan_page(hints, |hint| {
            if Instant::now() >= deadline || candidate_store.mark_visited(&hint).is_err() {
                return PageVisit::Stop;
            }
            let id = hint.id;
            if id == current_work_item {
                return PageVisit::Continue;
            }
            let projection_started = Instant::now();
            cleanup_observation_trace("candidate_projection", "in", Duration::ZERO);
            let projected = super::lifecycle_lock_guard::with_nonblocking_committed_reads(|| {
                if let Ok((receipt, _, _, sequence)) =
                    super::resource_lifecycle::resolve_resource_finalization_head(primary, &id)
                    && sequence == 0
                    && receipt.is_post_merge_sync()
                    && receipt.result.disposition
                        == cockpit_protocol::ResourceFinalizationDisposition::Retained
                {
                    return Ok(Some((
                        "pending".to_owned(),
                        vec!["read_status".to_owned(), "record_finalization".to_owned()],
                        CleanupCandidate::ResourceBound,
                    )));
                }
                let status = super::status_projection::work_item_status_snapshot_with_runtime(
                    primary, &id, runtime,
                )?;
                Ok::<_, super::ObserverError>(
                    status
                        .completion_domains
                        .get("resourceCleanup")
                        .filter(|recorded| unfinished(&status.lifecycle_phase, recorded))
                        .map(|recorded| {
                            let resource_bound = status.lifecycle_phase == "archived"
                                && status
                                    .safe_actions
                                    .iter()
                                    .any(|action| action == "finalize_verify");
                            let candidate = if status.lifecycle_phase == "closed"
                                && status
                                    .safe_actions
                                    .iter()
                                    .any(|action| action == "cleanup_auxiliary_resources")
                            {
                                CleanupCandidate::OrdinaryClosed
                            } else if !resource_bound {
                                CleanupCandidate::Other
                            } else if recorded == "pending" && status.verification == "verified" {
                                CleanupCandidate::AwaitingFirstReceipt
                            } else {
                                CleanupCandidate::ResourceBound
                            };
                            (recorded.clone(), status.safe_actions, candidate)
                        }),
                )
            });
            cleanup_observation_trace("candidate_projection", "out", projection_started.elapsed());
            let (recorded, actions, candidate) = match projected {
                Ok(Some(item)) => item,
                Ok(None) => return PageVisit::Continue,
                Err(_) => return PageVisit::Defer,
            };
            if matches!(candidate, CleanupCandidate::OrdinaryClosed) {
                use LocalObservationReason::OrdinaryCleanupObservationBudgetExhausted;
                let reason = if Instant::now() >= deadline {
                    Some(OrdinaryCleanupObservationBudgetExhausted)
                } else {
                    let started = Instant::now();
                    cleanup_observation_trace("record_absence", "in", Duration::ZERO);
                    let result =
                        super::resource_lifecycle::record_ordinary_cleanup_if_already_absent(
                            primary, &id, runtime,
                        );
                    cleanup_observation_trace("record_absence", "out", started.elapsed());
                    match result {
                        Ok(_) => None,
                        Err(_) if Instant::now() >= deadline => {
                            Some(OrdinaryCleanupObservationBudgetExhausted)
                        }
                        Err(error) => Some(ordinary_cleanup_hold_reason(&error)),
                    }
                };
                let complete = reason.is_none();
                items.push(CleanupRecheckItem {
                    work_item_id: id,
                    recorded_cleanup: if complete {
                        "verified".into()
                    } else {
                        recorded
                    },
                    confirmation: if complete {
                        "observed_already_absent"
                    } else {
                        "unconfirmed"
                    },
                    remote_confirmation: None,
                    local_observation_reason: reason,
                    local_observation_reason_text: reason
                        .as_ref()
                        .map(LocalObservationReason::text),
                    safe_actions: if complete {
                        vec!["read_status".into()]
                    } else {
                        actions
                    },
                });
                return PageVisit::Continue;
            }
            let Some(observe) = observe else {
                return PageVisit::Continue;
            };
            let (confirmation, attempted, local_observation_reason) = if Instant::now() < deadline {
                let (observed, attempted, local_reason) =
                    observe_pending(&context, &id, candidate, &store, deadline, observe);
                (Some(observed), attempted, local_reason)
            } else {
                (None, false, None)
            };
            items.push(CleanupRecheckItem {
                work_item_id: id,
                recorded_cleanup: recorded,
                confirmation: "unconfirmed",
                remote_confirmation: confirmation,
                local_observation_reason,
                local_observation_reason_text: local_observation_reason
                    .as_ref()
                    .map(LocalObservationReason::text),
                safe_actions: actions,
            });
            network_attempted |= attempted;
            cleanup_observation_page_visit!(Instant::now(), deadline, attempted)
        });
        if items.is_empty() && !deferred {
            return None;
        }
        let reason = deferred.then(|| {
            if Instant::now() >= deadline {
                LocalScanReason::CleanupObservationBudgetExhausted
            } else {
                LocalScanReason::CandidateObservationDeferred
            }
        });
        Some(CleanupRecheckReport {
            state: if deferred {
                ScanState::LocalScanIncomplete
            } else {
                ScanState::PendingConfirmation
            },
            network_observation: if network_attempted {
                NetworkObservation::ReadOnlyAttempted
            } else {
                NetworkObservation::NotAttempted
            },
            reason_text: reason.as_ref().map(LocalScanReason::text),
            reason,
            items,
        })
    };
    after_checkpoint(state, || {
        cockpit_git::with_observation_deadline(deadline, scan)
    })
}

const ARCHIVE_RELATIVE_PATH: &str = ".ai/work-items/archive";
const MAX_CHANGED_ARCHIVE_PATHS_BYTES: usize = 8 * 1024 * 1024;

#[cfg(test)]
fn discovery_test_timer() -> Option<Instant> {
    (std::env::var_os("COCKPIT_TEST_CLEANUP_OBSERVATION_TRACE").as_deref()
        == Some(std::ffi::OsStr::new("1")))
    .then(Instant::now)
}

#[cfg(test)]
fn discovery_test_trace<T, E: std::fmt::Debug>(
    stage: &str,
    started: Option<Instant>,
    result: &Result<T, E>,
) {
    if let Some(started) = started {
        let now = Instant::now();
        let remaining_ms = cockpit_git::inherited_observation_deadline()
            .map(|deadline| deadline.saturating_duration_since(now).as_millis());
        eprintln!(
            "COCKPIT_CLEANUP_DISCOVERY:{stage}:elapsed_ms={}:remaining_ms={remaining_ms:?}:error={:?}",
            now.saturating_duration_since(started).as_millis(),
            result.as_ref().err()
        );
    }
}

fn primary_discovery_location(
    root: &Path,
) -> Result<
    (
        std::path::PathBuf,
        cockpit_git::GitRepository,
        std::path::PathBuf,
    ),
    discovery::StoreError,
> {
    #[cfg(test)]
    let timer = discovery_test_timer();
    let layout = super::status_projection::discover_worktree_layout(root);
    #[cfg(test)]
    discovery_test_trace("worktree-layout", timer, &layout);
    let layout = layout.map_err(|_| discovery::StoreError::Unavailable)?;
    #[cfg(test)]
    let timer = discovery_test_timer();
    let git = cockpit_git::GitRepository::discover(&layout.primary);
    #[cfg(test)]
    discovery_test_trace("git-discover", timer, &git);
    let git = git.map_err(|_| discovery::StoreError::Unavailable)?;
    #[cfg(test)]
    let timer = discovery_test_timer();
    let topology = git.topology();
    #[cfg(test)]
    discovery_test_trace("git-topology", timer, &topology);
    let topology = topology.map_err(|_| discovery::StoreError::Unavailable)?;
    Ok((layout.primary, git, topology.common_dir))
}

pub(crate) fn cleanup_discovery_needs_refresh(root: &Path) -> bool {
    cockpit_git::with_observation_deadline(Instant::now() + SCAN_BUDGET, || {
        let (primary, git, common) = primary_discovery_location(root).ok()?;
        let archive = primary.join(ARCHIVE_RELATIVE_PATH);
        if !archive.symlink_metadata().ok()?.file_type().is_dir() {
            return None;
        }
        let Some(store) = DiscoveryStore::open_existing(&common, Lane::Backfill).ok()? else {
            return Some(true);
        };
        let head = git.committed_head_bounded().ok()?;
        Some(store.snapshot().ok()?.as_deref() != Some(head.as_str()))
    })
    .unwrap_or(false)
}

pub(crate) fn refresh_cleanup_discovery(root: &Path) -> Result<(), super::ObserverError> {
    let discover = || -> Result<(), discovery::StoreError> {
        let (primary, git, common) = primary_discovery_location(root)?;
        #[cfg(test)]
        let timer = discovery_test_timer();
        let store = DiscoveryStore::open(&common, Lane::Backfill);
        #[cfg(test)]
        discovery_test_trace("store-open", timer, &store);
        let store = store?;
        #[cfg(test)]
        let timer = discovery_test_timer();
        let observation = store.observe_backfill();
        #[cfg(test)]
        discovery_test_trace("store-observe-backfill", timer, &observation);
        let observation = observation?;
        #[cfg(test)]
        let timer = discovery_test_timer();
        let head = git.committed_head_bounded();
        #[cfg(test)]
        discovery_test_trace("git-head", timer, &head);
        let head = head.map_err(|_| discovery::StoreError::Unavailable)?;
        let before = observation.snapshot();
        if before == Some(head.as_str()) {
            return Ok(());
        }
        let Some(previous) = before else {
            #[cfg(test)]
            let timer = discovery_test_timer();
            let result = discovery::publish_local_inventory(&primary, observation, head);
            #[cfg(test)]
            discovery_test_trace("store-publish-inventory", timer, &result);
            return result;
        };
        #[cfg(test)]
        let timer = discovery_test_timer();
        let changed = git.changed_committed_paths_bounded(
            previous,
            &head,
            ARCHIVE_RELATIVE_PATH,
            MAX_CHANGED_ARCHIVE_PATHS_BYTES,
        );
        #[cfg(test)]
        discovery_test_trace("git-changed-paths", timer, &changed);
        let changed = changed.map_err(|_| discovery::StoreError::Unavailable)?;
        if !changed.success || (!changed.stdout.is_empty() && !changed.stdout.ends_with(&[0])) {
            #[cfg(test)]
            if discovery_test_timer().is_some() {
                eprintln!(
                    "COCKPIT_CLEANUP_DISCOVERY:git-changed-paths-invalid:success={}:exit_code={:?}:nul_terminated={}",
                    changed.success,
                    changed.exit_code(),
                    changed.stdout.is_empty() || changed.stdout.ends_with(&[0])
                );
            }
            return Err(discovery::StoreError::Unavailable);
        }
        let prefix = format!("{ARCHIVE_RELATIVE_PATH}/");
        let ids = changed.stdout.split(|&byte| byte == 0).filter_map(|path| {
            let id = std::str::from_utf8(path)
                .ok()?
                .strip_prefix(&prefix)?
                .strip_suffix(".contract.json")?;
            (id.len() <= 512 && super::validate_work_item_id(id).is_ok()).then(|| Ok(id.to_owned()))
        });
        #[cfg(test)]
        let timer = discovery_test_timer();
        let result = store.publish_snapshot(observation, head, ids);
        #[cfg(test)]
        discovery_test_trace("store-publish-snapshot", timer, &result);
        result
    };
    cockpit_git::with_observation_deadline(Instant::now() + SCAN_BUDGET, discover).map_err(
        |error| super::ObserverError::State {
            path: root.to_path_buf(),
            message: format!("local cleanup discovery is not complete: {error:?}"),
        },
    )
}

fn publish_cleanup_candidate(root: &Path, work_item_id: &str) -> Result<(), discovery::StoreError> {
    let git = cockpit_git::GitRepository::discover(root)
        .map_err(|_| discovery::StoreError::Unavailable)?;
    let topology = git
        .topology()
        .map_err(|_| discovery::StoreError::Unavailable)?;
    let store = DiscoveryStore::open(&topology.common_dir, Lane::Live)?;
    store.publish(vec![work_item_id.to_owned()])
}

fn registration_error(root: &Path, error: discovery::StoreError) -> super::ObserverError {
    super::ObserverError::State {
        path: root.to_path_buf(),
        message: format!("cleanup candidate could not be recorded: {error:?}"),
    }
}

pub(super) fn register_cleanup_candidate(
    root: &Path,
    work_item_id: &str,
) -> Result<(), super::ObserverError> {
    publish_cleanup_candidate(root, work_item_id).map_err(|error| registration_error(root, error))
}

fn first_primary_archive_landing_will_be_new(
    root: &Path,
    work_item_id: &str,
) -> Result<bool, discovery::StoreError> {
    cockpit_git::with_read_only_observation(|| {
        let (_, git, common) = primary_discovery_location(root)?;
        let absent_at = |revision: &str| {
            let relative = format!("{ARCHIVE_RELATIVE_PATH}/{work_item_id}.contract.json");
            let output = git
                .committed_path_bounded(revision, &relative, 4096)
                .map_err(|_| discovery::StoreError::Unavailable)?;
            if output.success {
                Ok(output.stdout.is_empty())
            } else {
                Err(discovery::StoreError::Unavailable)
            }
        };
        let head = git
            .committed_head_bounded()
            .map_err(|_| discovery::StoreError::Unavailable)?;
        if !absent_at(&head)? {
            return Ok(false);
        }
        if let Some(store) = DiscoveryStore::open_existing(&common, Lane::Backfill)?
            && let Some(indexed) = store.snapshot()?
            && indexed != head
        {
            return absent_at(&indexed);
        }
        Ok(true)
    })
}

pub(super) fn register_archive_cleanup_candidate(
    root: &Path,
    work_item_id: &str,
    ordinary: impl FnOnce() -> Result<bool, super::ObserverError>,
) -> Result<Option<super::ArchiveCleanupDiscovery>, super::ObserverError> {
    match publish_cleanup_candidate(root, work_item_id) {
        Ok(()) => Ok(None),
        Err(discovery::StoreError::Busy) if ordinary()? => {
            let reason = match first_primary_archive_landing_will_be_new(root, work_item_id) {
                Ok(true) => {
                    return Ok(Some(
                        super::ArchiveCleanupDiscovery::PendingReindexAfterPrimaryCommit,
                    ));
                }
                Ok(false) => "first primary archive landing is not a new discovery path".into(),
                Err(error) => format!("primary archive rediscovery proof unavailable: {error:?}"),
            };
            Err(super::ObserverError::State {
                path: root.to_path_buf(),
                message: format!("cleanup candidate could not be recorded: Busy; {reason}"),
            })
        }
        Err(error) => Err(registration_error(root, error)),
    }
}

struct CleanupObservationContext<'a> {
    primary: &'a Path,
    runtime: &'a RuntimeContext,
    caller: Option<&'a TaskAuthorizationCaller>,
    git: &'a cockpit_git::GitRepository,
}

fn observe_pending(
    context: &CleanupObservationContext<'_>,
    id: &str,
    candidate: CleanupCandidate,
    store: &pending::PendingStore,
    deadline: Instant,
    observe: RemoteObserver<'_>,
) -> (pending::Confirmation, bool, Option<LocalObservationReason>) {
    use crate::resource_lifecycle::cleanup_observation::{
        bind_retained_cleanup_observation, cleanup_observation_binding_is_current,
        first_retained_receipt_is_absent,
    };
    use pending::{Confirmation, Pending};
    let CleanupObservationContext {
        primary,
        runtime,
        caller,
        git,
    } = *context;
    let bind = || {
        crate::lifecycle_lock_guard::read_provider(primary, id, |root| {
            if matches!(candidate, CleanupCandidate::AwaitingFirstReceipt)
                && first_retained_receipt_is_absent(root, id)
            {
                return Ok(Err(BindingHold::AwaitingFirstReceipt));
            }
            Ok(
                bind_retained_cleanup_observation(root, id, runtime, caller, git)?
                    .ok_or(BindingHold::Unconfirmed),
            )
        })
    };
    #[cfg(test)]
    let diagnostic_started = Instant::now();
    let binding = bind();
    #[cfg(test)]
    eprintln!(
        "cleanup recheck pre-bind ms={} remaining={} state={}",
        diagnostic_started.elapsed().as_millis(),
        deadline
            .saturating_duration_since(Instant::now())
            .as_millis(),
        match &binding {
            Ok(Ok(_)) => "bound",
            Ok(Err(BindingHold::AwaitingFirstReceipt)) => "awaiting_retained_receipt",
            Ok(Err(BindingHold::Unconfirmed)) => "no_binding",
            Err(_) => "unavailable",
        }
    );
    let bound = match binding {
        Ok(Ok(bound)) => bound,
        Ok(Err(BindingHold::AwaitingFirstReceipt)) => {
            return (
                Confirmation::BindingUnconfirmed,
                false,
                Some(LocalObservationReason::AwaitingRetainedReceipt),
            );
        }
        Ok(Err(BindingHold::Unconfirmed)) | Err(_) => {
            return (
                Confirmation::BindingUnconfirmed,
                false,
                candidate.blocked_reason(),
            );
        }
    };
    let mut record = Pending {
        subject: bound.subject.clone(),
        attempted_at: crate::now(),
        confirmation: Confirmation::ObservationInterrupted,
    };
    if store.write(&record).is_err() {
        return (Confirmation::BindingUnconfirmed, false, None);
    }
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return (Confirmation::ObservationInterrupted, false, None);
    }
    let observation = observe(git, &bound, remaining);
    record.confirmation = if Instant::now() < deadline
        && matches!(
            crate::lifecycle_lock_guard::read_provider(primary, id, |root| {
                cleanup_observation_binding_is_current(root, runtime, caller, git, &bound)
            }),
            Ok(true)
        ) {
        Confirmation::from_observation(observation, &record.subject.expected_revision)
    } else {
        Confirmation::BindingUnconfirmed
    };
    if store.write(&record).is_err() {
        return (Confirmation::ObservationInterrupted, true, None);
    }
    (record.confirmation, true, None)
}

pub(super) fn previously_recorded_remote_confirmation(
    root: &Path,
    work_item_id: &str,
    repository_id: &str,
) -> Option<String> {
    let git = cockpit_git::GitRepository::discover(root).ok()?;
    let topology = git.topology().ok()?;
    let previous = pending::PendingStore::open_existing(&topology.common_dir)?
        .read(work_item_id)
        .ok()??;
    let subject = previous.subject;
    let (contract, digest) =
        crate::resource_lifecycle::archived_contract_digest(root, work_item_id).ok()?;
    let (retained, _, retained_digest) =
        crate::resource_lifecycle::read_resource_finalization_head(root, work_item_id).ok()?;
    let sync = retained.post_merge_sync.as_ref()?;
    let endpoint = git.unique_fetch_remote_url(&sync.sync_pull_request.base_remote)?;
    (subject.repository_id == repository_id
        && subject.repository_id == contract.repository_id
        && subject.contract_digest == digest
        && subject.retained_digest == retained_digest
        && subject.configured_remote_digest
            == cockpit_core::Digest::sha256_bytes(endpoint.as_bytes())
        && subject.full_ref == sync.remote_branch_ref
        && subject.expected_revision == sync.sync_pull_request.head_revision)
        .then_some(())?;
    serde_json::to_value(previous.confirmation)
        .ok()?
        .as_str()
        .map(str::to_owned)
}

struct ScanLock(std::fs::File);

impl Drop for ScanLock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

fn try_common_scan_lock(common_dir: &Path) -> Result<Option<ScanLock>, ()> {
    let parent = cap_std::fs::Dir::open_ambient_dir(common_dir, cap_std::ambient_authority())
        .map_err(|_| ())?;
    let name = "cockpit-cleanup-recheck.lock";
    let path = common_dir.join(name);
    let file = super::open_or_create_cap_nofollow(&parent, name, &path).map_err(|_| ())?;
    match file.try_lock() {
        Ok(()) => Ok(Some(ScanLock(file))),
        Err(std::fs::TryLockError::WouldBlock) => Ok(None),
        Err(std::fs::TryLockError::Error(_)) => Err(()),
    }
}

fn after_checkpoint<T>(state: &str, scan: impl FnOnce() -> Option<T>) -> Option<T> {
    if state == cockpit_core::ActiveWorkItemSummaryState::Checkpointed.as_str() {
        scan()
    } else {
        None
    }
}

fn unavailable(deadline: Instant) -> CleanupRecheckReport {
    let reason = if Instant::now() >= deadline {
        LocalScanReason::CleanupObservationBudgetExhausted
    } else {
        LocalScanReason::CleanupScanCouldNotReadRepository
    };
    CleanupRecheckReport {
        state: ScanState::LocalScanUnavailable,
        network_observation: NetworkObservation::NotAttempted,
        reason_text: Some(reason.text()),
        reason: Some(reason),
        items: Vec::new(),
    }
}

fn unfinished(phase: &str, recorded: &str) -> bool {
    matches!(phase, "archived" | "closed") && matches!(recorded, "pending" | "failed" | "unknown")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleanup_recheck_runs_only_after_a_successful_checkpoint() {
        for state in [
            "implementation_active",
            "blocked",
            "review_required",
            "checkpoint_blocked",
        ] {
            assert_eq!(
                after_checkpoint(state, || -> Option<()> { panic!("unexpected scan") }),
                None
            );
        }
        assert_eq!(
            serde_json::to_value(
                after_checkpoint("checkpointed", || Some(unavailable(
                    Instant::now() + SCAN_BUDGET
                )))
                .unwrap()
            )
            .unwrap()["networkObservation"],
            "not_attempted"
        );
    }

    #[test]
    fn cleanup_namespace_and_deadline_are_checked_as_observed_values() {
        let locked = Path::new("synthetic-common-a");
        let changed = Path::new("synthetic-common-b");
        let now = Instant::now();
        let deadline = now + Duration::from_secs(1);
        for (observed, instant, expected) in [
            (Ok(locked), now, true),
            (Ok(changed), now, false),
            (Err(()), now, false),
            (Ok(locked), deadline, false),
        ] {
            assert_eq!(
                cleanup_scan_may_read_locked_namespace!(
                    observed,
                    locked,
                    instant,
                    deadline,
                    |current: &Path, expected: &Path| current == expected
                ),
                expected
            );
        }
    }

    #[test]
    fn cleanup_recheck_does_not_advance_past_a_successful_probe() {
        let common = tempfile::tempdir().unwrap();
        let store = DiscoveryStore::open(common.path(), Lane::Live).unwrap();
        store
            .publish(vec!["WI-001-first".into(), "WI-002-second".into()])
            .unwrap();
        let mut attempted = Vec::new();
        for _ in 0..3 {
            let page = store.next_page().unwrap();
            scan_page(page, |hint| {
                store.mark_visited(&hint).unwrap();
                attempted.push(hint.id);
                PageVisit::Attempted
            });
        }
        assert_eq!(attempted, ["WI-001-first", "WI-002-second", "WI-001-first"]);
    }

    #[test]
    fn cleanup_recheck_repeated_short_discovery_does_not_starve_archive_suffix() {
        let archive = tempfile::tempdir().unwrap();
        let common = tempfile::tempdir().unwrap();
        let archive_dir = archive.path().join(".ai/work-items/archive");
        std::fs::create_dir_all(&archive_dir).unwrap();
        let expected: std::collections::BTreeSet<String> =
            (1..=4).map(|id| format!("WI-{id:03}-old")).collect();
        for id in &expected {
            std::fs::write(archive_dir.join(format!("{id}.contract.json")), b"{}").unwrap();
        }
        let store = DiscoveryStore::open(common.path(), Lane::Backfill).unwrap();
        discovery::publish_local_inventory(
            archive.path(),
            store.observe_backfill().unwrap(),
            "fixture".into(),
        )
        .unwrap();
        let mut discovered = std::collections::BTreeSet::new();
        for _ in 0..16 {
            let store = DiscoveryStore::open(common.path(), Lane::Backfill).unwrap();
            let hints = store.next_page().unwrap();
            assert!(hints.len() <= discovery::CANDIDATES_PER_PAGE);
            scan_page(hints, |hint| {
                store.mark_visited(&hint).unwrap();
                discovered.insert(hint.id);
                PageVisit::Attempted
            });
        }
        assert_eq!(discovered, expected);
    }

    #[test]
    fn cleanup_discovery_incrementally_indexes_git_imported_archives() {
        fn git(root: &Path, args: &[&str]) {
            let output = std::process::Command::new("git")
                .arg("-C")
                .arg(root)
                .args([
                    "-c",
                    "user.name=Fixture",
                    "-c",
                    "user.email=fixture@example.invalid",
                ])
                .args(args)
                .output()
                .unwrap();
            assert!(output.status.success(), "{:?}", output.stderr);
        }
        let root = tempfile::tempdir().unwrap();
        git(root.path(), &["init", "--quiet", "-b", "develop"]);
        let archive = root.path().join(ARCHIVE_RELATIVE_PATH);
        std::fs::create_dir_all(&archive).unwrap();
        std::fs::write(archive.join("WI-001-original.contract.json"), b"{}").unwrap();
        git(root.path(), &["add", "--", ARCHIVE_RELATIVE_PATH]);
        git(
            root.path(),
            &[
                "commit",
                "--quiet",
                "--no-gpg-sign",
                "-m",
                "fixture baseline",
            ],
        );
        refresh_cleanup_discovery(root.path()).unwrap();
        assert!(!cleanup_discovery_needs_refresh(root.path()));
        std::fs::write(archive.join("WI-002-imported.contract.json"), b"{}").unwrap();
        std::fs::write(archive.join("unrelated.txt"), b"ignored").unwrap();
        git(root.path(), &["add", "--", ARCHIVE_RELATIVE_PATH]);
        git(
            root.path(),
            &["commit", "--quiet", "--no-gpg-sign", "-m", "fixture sync"],
        );
        assert!(cleanup_discovery_needs_refresh(root.path()));
        refresh_cleanup_discovery(root.path()).unwrap();
        assert!(!cleanup_discovery_needs_refresh(root.path()));
        let (_, _, common) = primary_discovery_location(root.path()).unwrap();
        let store = DiscoveryStore::open_existing(&common, Lane::Backfill)
            .unwrap()
            .expect("backfill store after discovery");
        let first = store.next_page().unwrap().remove(0);
        assert_eq!(first.id, "WI-001-original");
        store.mark_visited(&first).unwrap();
        assert_eq!(store.next_page().unwrap()[0].id, "WI-002-imported");
    }

    #[test]
    fn cleanup_recheck_ignores_verified_and_active_items() {
        assert!(unfinished("archived", "pending"));
        assert!(unfinished("closed", "failed"));
        assert!(unfinished("closed", "unknown"));
        assert!(!unfinished("closed", "verified"));
        assert!(!unfinished("archived", "not_started"));
        assert!(!unfinished("checkpointed", "pending"));
    }
    #[test]
    fn cleanup_recheck_does_not_wait_for_another_scan_in_the_same_repository() {
        let first_repo = tempfile::tempdir().unwrap();
        let second_repo = tempfile::tempdir().unwrap();
        let first = try_common_scan_lock(first_repo.path()).unwrap().unwrap();
        assert!(try_common_scan_lock(first_repo.path()).unwrap().is_none());
        assert!(try_common_scan_lock(second_repo.path()).unwrap().is_some());
        drop(first);
        assert!(try_common_scan_lock(first_repo.path()).unwrap().is_some());
    }
    #[test]
    fn cleanup_recheck_shares_the_same_lock_across_linked_worktrees() {
        fn fixture_git(root: &Path, arguments: &[&str]) {
            let output = std::process::Command::new("git")
                .current_dir(root)
                .args(arguments)
                .output()
                .expect("fixture Git");
            assert!(output.status.success(), "{:?}", output.stderr);
        }

        let root = tempfile::tempdir().unwrap();
        let primary = root.path().join("project");
        let linked = root.path().join("linked");
        std::fs::create_dir(&primary).unwrap();
        fixture_git(&primary, &["init", "--quiet", "-b", "develop"]);
        fixture_git(
            &primary,
            &[
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "commit",
                "--quiet",
                "--no-gpg-sign",
                "--allow-empty",
                "-m",
                "fixture",
            ],
        );
        fixture_git(
            &primary,
            &[
                "worktree",
                "add",
                "--quiet",
                "--detach",
                linked.to_str().unwrap(),
                "HEAD",
            ],
        );
        let primary_common =
            cockpit_git::GitRepository::observe_worktree_common_dir(&primary).unwrap();
        let linked_common =
            cockpit_git::GitRepository::observe_worktree_common_dir(&linked).unwrap();
        assert_eq!(primary_common, linked_common);
        let first = try_common_scan_lock(&primary_common).unwrap().unwrap();
        assert!(try_common_scan_lock(&linked_common).unwrap().is_none());
        drop(first);
        assert!(try_common_scan_lock(&linked_common).unwrap().is_some());
    }
    #[test]
    fn cleanup_recheck_does_not_wait_for_a_work_item_writer() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().canonicalize().unwrap();
        let locks = path.join(".ai/locks");
        std::fs::create_dir_all(&locks).unwrap();
        let lock = std::fs::File::create(locks.join("WI-001-busy.lifecycle.lock")).unwrap();
        lock.try_lock().unwrap();
        let observed: Result<(), crate::ObserverError> =
            crate::lifecycle_lock_guard::with_nonblocking_committed_reads(|| {
                crate::lifecycle_lock_guard::read_committed(&path, "WI-001-busy", |_| {
                    panic!("must not read governance while the Work Item writer is active")
                })
            });
        assert!(
            observed
                .unwrap_err()
                .to_string()
                .contains("verification_publication_busy")
        );
    }
}
