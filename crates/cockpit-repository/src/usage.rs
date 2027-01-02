use super::{
    ObserverError, acquire_lifecycle_lock, create_and_open_cap_directory,
    open_cap_directory_nofollow_strict, open_or_create_cap_nofollow,
    read_cap_file_nofollow_bounded, reject_duplicate_json_keys, repository_id,
    require_current_action_admission, validate_work_item_id,
};
use cap_fs_ext::{DirExt, OpenOptionsFollowExt};
use cap_std::ambient_authority;
use cap_std::fs::Dir;
use chrono::{DateTime, SecondsFormat, Utc};
use cockpit_core::Digest;
use cockpit_protocol::{
    RuntimeContext, TaskOutcomeReport, USAGE_SCHEMA_VERSION, UsageAssurance, UsageCoverage,
    UsageReceipt, UsageReceiptRef, UsageRecordRequest, UsageSourceKind, UsageSubtotal,
    UsageSummary, UsageTokenCounts,
};
use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind;
use std::io::Write as _;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

const MAX_USAGE_RECEIPT_BYTES: u64 = 64 * 1024;
const MAX_USAGE_EVIDENCE_BYTES: usize = 4 * 1024 * 1024;
static NEXT_USAGE_WRITE_ID: AtomicU64 = AtomicU64::new(0);

pub(super) fn write_immutable_sidecar(
    parent: &Dir,
    name: &str,
    path: &Path,
    bytes: &[u8],
) -> Result<(), ObserverError> {
    let sequence = NEXT_USAGE_WRITE_ID.fetch_add(1, Ordering::Relaxed);
    let temporary = format!("{name}.receipt-tmp-{}-{sequence}", std::process::id());
    let temporary_path = path.with_file_name(&temporary);
    let mut options = cap_std::fs::OpenOptions::new();
    options
        .write(true)
        .create_new(true)
        .follow(cap_fs_ext::FollowSymlinks::No);
    let mut file = parent
        .open_with(&temporary, &options)
        .map_err(|source| read_error(&temporary_path, source))?
        .into_std();
    if let Err(source) = file.write_all(bytes).and_then(|()| file.sync_all()) {
        let _ = parent.remove_file(&temporary);
        return Err(read_error(&temporary_path, source));
    }
    drop(file);
    let installed = match parent.hard_link(&temporary, parent, name) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == ErrorKind::AlreadyExists => {
            read_cap_file_nofollow_bounded(parent, name, path, bytes.len() as u64).and_then(
                |existing| {
                    if existing == bytes {
                        Ok(())
                    } else {
                        Err(state_error(
                            path,
                            "immutable evidence sidecar already exists with different content",
                        ))
                    }
                },
            )
        }
        Err(source) => Err(read_error(path, source)),
    };
    let _ = parent.remove_file(&temporary);
    installed?;
    #[cfg(not(windows))]
    {
        let mut options = cap_std::fs::OpenOptions::new();
        options.read(true);
        parent
            .open_with(".", &options)
            .map(|directory| directory.into_std().sync_all())
            .and_then(|result| result)
            .map_err(|source| read_error(path.parent().unwrap_or(path), source))?;
    }
    Ok(())
}

fn state_error(path: &Path, message: impl Into<String>) -> ObserverError {
    ObserverError::State {
        path: path.to_path_buf(),
        message: message.into(),
    }
}

fn read_error(path: &Path, source: std::io::Error) -> ObserverError {
    ObserverError::Read {
        path: path.to_path_buf(),
        source,
    }
}

fn usage_ai_directory(root: &Path) -> Result<Dir, ObserverError> {
    let base = Dir::open_ambient_dir(root, ambient_authority())
        .map_err(|source| read_error(root, source))?;
    open_cap_directory_nofollow_strict(&base, ".ai", &root.join(".ai"))
}

fn usage_directory(root: &Path, ai: &Dir, create: bool) -> Result<Option<Dir>, ObserverError> {
    let evidence = open_cap_directory_nofollow_strict(ai, "evidence", &root.join(".ai/evidence"))?;
    let path = root.join(".ai/evidence/usage");
    if create {
        return create_and_open_cap_directory(&evidence, "usage", &path).map(Some);
    }
    match evidence.open_dir_nofollow("usage") {
        Ok(directory) => {
            let metadata = directory
                .dir_metadata()
                .map_err(|source| read_error(&path, source))?;
            if !metadata.is_dir() || metadata.file_type().is_symlink() {
                return Err(state_error(
                    &path,
                    "usage directory is not a regular directory",
                ));
            }
            Ok(Some(directory))
        }
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(source) => Err(read_error(&path, source)),
    }
}

fn usage_lock(root: &Path, ai: &Dir, create: bool) -> Result<fs::File, ObserverError> {
    let locks_path = root.join(".ai/locks");
    let locks = if create {
        create_and_open_cap_directory(ai, "locks", &locks_path)?
    } else {
        open_cap_directory_nofollow_strict(ai, "locks", &locks_path)?
    };
    let path = locks_path.join("usage.lock");
    if create {
        open_or_create_cap_nofollow(&locks, "usage.lock", &path)
    } else {
        let mut options = cap_std::fs::OpenOptions::new();
        options.read(true).follow(cap_fs_ext::FollowSymlinks::No);
        let file = locks
            .open_with("usage.lock", &options)
            .map_err(|source| read_error(&path, source))?
            .into_std();
        if !file
            .metadata()
            .map_err(|source| read_error(&path, source))?
            .is_file()
        {
            return Err(state_error(&path, "usage lock must be a regular file"));
        }
        Ok(file)
    }
}

pub(super) fn now_nanos() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Nanos, true)
}

pub(super) fn lifecycle_time_with(clock: impl FnOnce() -> DateTime<Utc>) -> String {
    clock().to_rfc3339_opts(SecondsFormat::Nanos, true)
}

#[cfg(test)]
type LifecycleTestClock = Box<dyn FnMut() -> DateTime<Utc>>;

#[cfg(test)]
std::thread_local! {
    static LIFECYCLE_TEST_CLOCK: std::cell::RefCell<Option<LifecycleTestClock>> =
        std::cell::RefCell::new(None);
}

#[cfg(test)]
fn with_lifecycle_test_clock<T>(
    clock: impl FnMut() -> DateTime<Utc> + 'static,
    run: impl FnOnce() -> T,
) -> T {
    struct ResetClock;
    impl Drop for ResetClock {
        fn drop(&mut self) {
            LIFECYCLE_TEST_CLOCK.with(|slot| *slot.borrow_mut() = None);
        }
    }
    LIFECYCLE_TEST_CLOCK.with(|slot| {
        assert!(
            slot.borrow_mut().replace(Box::new(clock)).is_none(),
            "nested lifecycle clock override"
        );
    });
    let _reset = ResetClock;
    run()
}

pub(super) fn lifecycle_now() -> String {
    #[cfg(test)]
    if let Some(now) =
        LIFECYCLE_TEST_CLOCK.with(|slot| slot.borrow_mut().as_mut().map(|clock| clock()))
    {
        return lifecycle_time_with(|| now);
    }
    lifecycle_time_with(Utc::now)
}

fn request_identity(request: &UsageRecordRequest) -> Digest {
    Digest::sha256_bytes(
        &serde_json::to_vec(&(
            &request.repository_id,
            &request.work_item_id,
            request.source_kind,
            &request.source_event_id,
        ))
        .expect("usage identity serializes"),
    )
}

fn receipt_name(request: &UsageRecordRequest) -> String {
    format!(
        "{}.json",
        &request_identity(request).to_string()["sha256:".len()..]
    )
}

fn receipt_assurance(request: &UsageRecordRequest) -> (UsageAssurance, UsageAssurance) {
    (
        if request.reported_model.is_some() {
            UsageAssurance::CallerClaim
        } else {
            UsageAssurance::Unknown
        },
        if [
            request.input_tokens,
            request.output_tokens,
            request.cached_input_tokens,
            request.reasoning_tokens,
        ]
        .iter()
        .any(Option::is_some)
        {
            UsageAssurance::CallerClaim
        } else {
            UsageAssurance::Unknown
        },
    )
}

fn receipt_identity(receipt: &UsageReceipt) -> Digest {
    let binding = (
        receipt.schema_version,
        &receipt.request,
        &receipt.received_at,
        &receipt.source_observed_at,
        receipt.model_assurance,
        receipt.token_assurance,
    );
    Digest::sha256_bytes(&serde_json::to_vec(&binding).expect("usage receipt binding serializes"))
}

fn receipt_records(
    root: &Path,
    usage: &Dir,
) -> Result<Vec<(UsageReceipt, UsageReceiptRef)>, ObserverError> {
    let mut records = Vec::new();
    let usage_path = root.join(".ai/evidence/usage");
    for entry in usage
        .read_dir(".")
        .map_err(|source| read_error(&usage_path, source))?
    {
        let entry = entry.map_err(|source| read_error(&usage_path, source))?;
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| state_error(&usage_path, "usage directory name is not UTF-8"))?;
        validate_work_item_id(&name)?;
        let work_item_path = usage_path.join(&name);
        let work_item = open_cap_directory_nofollow_strict(usage, &name, &work_item_path)?;
        for file in work_item
            .read_dir(".")
            .map_err(|source| read_error(&work_item_path, source))?
        {
            let file = file.map_err(|source| read_error(&work_item_path, source))?;
            let file_name = file
                .file_name()
                .into_string()
                .map_err(|_| state_error(&work_item_path, "usage receipt name is not UTF-8"))?;
            if file_name.contains(".receipt-tmp-") {
                continue;
            }
            let path = work_item_path.join(&file_name);
            if file_name.len() != 69
                || !file_name.ends_with(".json")
                || !file_name[..64]
                    .bytes()
                    .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
            {
                return Err(state_error(&path, "unexpected usage receipt entry"));
            }
            let bytes = read_cap_file_nofollow_bounded(
                &work_item,
                &file_name,
                &path,
                MAX_USAGE_RECEIPT_BYTES,
            )?;
            reject_duplicate_json_keys(&bytes)
                .map_err(|message| state_error(&path, format!("invalid usage JSON: {message}")))?;
            let receipt: UsageReceipt = serde_json::from_slice(&bytes)
                .map_err(|error| state_error(&path, format!("invalid usage receipt: {error}")))?;
            let request = &receipt.request;
            let expected_assurance = receipt_assurance(request);
            if receipt.schema_version != USAGE_SCHEMA_VERSION
                || request.validate().is_err()
                || request.repository_id != repository_id(root).to_string()
                || request.work_item_id != name
                || receipt_name(request) != file_name
                || receipt.receipt_id != receipt_identity(&receipt)
                || DateTime::parse_from_rfc3339(&receipt.received_at).is_err()
                || receipt.source_observed_at.is_some()
                || request.source_observed_at.is_some()
                || (receipt.model_assurance, receipt.token_assurance) != expected_assurance
            {
                return Err(state_error(
                    &path,
                    "usage receipt binding or provenance is invalid",
                ));
            }
            records.push((
                receipt,
                UsageReceiptRef {
                    path: format!(".ai/evidence/usage/{name}/{file_name}"),
                    digest: Digest::sha256_bytes(&bytes),
                },
            ));
        }
    }
    records.sort_by(|left, right| left.1.path.cmp(&right.1.path));
    Ok(records)
}

pub(super) fn validate_frozen_usage_snapshot(
    root: &Path,
    frozen: &UsageSummary,
) -> Result<(), ObserverError> {
    let observed =
        query_work_item_usage_unchecked(root, &frozen.work_item_id, Some(&frozen.cutoff), None)?;
    if observed.receipt_refs != frozen.receipt_refs {
        return Err(state_error(
            &root.join(format!(".ai/evidence/usage/{}", frozen.work_item_id)),
            "frozen usage receipt refs are missing or changed",
        ));
    }
    Ok(())
}

pub(super) struct ValidatedFrozenUsage {
    pub(super) usage: Option<UsageSummary>,
    pub(super) final_report: Option<TaskOutcomeReport>,
}

pub(super) fn validate_existing_frozen_usage_snapshots(
    root: &Path,
    work_item_id: &str,
) -> Result<Option<UsageSummary>, ObserverError> {
    validate_existing_frozen_usage_and_report(root, work_item_id).map(|validated| validated.usage)
}

pub(super) fn validate_existing_frozen_usage_and_report(
    root: &Path,
    work_item_id: &str,
) -> Result<ValidatedFrozenUsage, ObserverError> {
    validate_frozen_usage_and_report_with_verified_finish(root, work_item_id, None)
}

pub(super) fn validate_frozen_usage_and_report_with_verified_finish(
    root: &Path,
    work_item_id: &str,
    captured_finish_usage: Option<UsageSummary>,
) -> Result<ValidatedFrozenUsage, ObserverError> {
    let finish_bound_usage = match captured_finish_usage {
        Some(usage) => Some(usage),
        None => super::read_archived_finish_bound_usage(root, work_item_id)?,
    };
    let mut prior_usage_claim = false;
    for phase in ["active", "archive"] {
        if phase == "archive" && finish_bound_usage.is_some() {
            prior_usage_claim = true;
            continue;
        }
        let relative = format!(".ai/work-items/{phase}/{work_item_id}.task-report.json");
        let path = root.join(&relative);
        match fs::symlink_metadata(&path) {
            Ok(metadata) if !metadata.is_file() => {
                return Err(state_error(
                    &path,
                    "frozen usage report is not a regular file",
                ));
            }
            Ok(_) => {}
            Err(error) if error.kind() == ErrorKind::NotFound => continue,
            Err(source) => return Err(read_error(&path, source)),
        }
        let bytes = super::registered_worktree_evidence::read_registered_worktree_file_bounded(
            root,
            &relative,
            MAX_USAGE_EVIDENCE_BYTES,
        )
        .map_err(|message| state_error(&path, message))?;
        let report: TaskOutcomeReport = serde_json::from_slice(&bytes)
            .map_err(|error| state_error(&path, format!("invalid frozen usage report: {error}")))?;
        if report.work_item_id != work_item_id || report.bindings.work_item_id != work_item_id {
            return Err(state_error(
                &path,
                "frozen usage report Work Item identity differs",
            ));
        }
        if let Some(summary) = report.usage.as_ref() {
            prior_usage_claim = true;
            if summary.work_item_id != work_item_id {
                return Err(state_error(
                    &path,
                    "frozen usage summary Work Item identity differs",
                ));
            }
            validate_frozen_usage_snapshot(root, summary)?;
        }
    }
    let relative = format!(".ai/decisions/{work_item_id}.close.json");
    let path = root.join(&relative);
    let mut close_usage = None;
    let mut final_report = None;
    match fs::symlink_metadata(&path) {
        Ok(metadata) if !metadata.is_file() => {
            return Err(state_error(
                &path,
                "frozen usage close decision is not a regular file",
            ));
        }
        Ok(_) => {
            let bytes = super::registered_worktree_evidence::read_registered_worktree_file_bounded(
                root,
                &relative,
                MAX_USAGE_EVIDENCE_BYTES,
            )
            .map_err(|message| state_error(&path, message))?;
            reject_duplicate_json_keys(&bytes)
                .map_err(|message| state_error(&path, format!("invalid close JSON: {message}")))?;
            let close: serde_json::Value = serde_json::from_slice(&bytes)
                .map_err(|error| state_error(&path, format!("invalid close decision: {error}")))?;
            if close["workItemId"] != work_item_id
                || close["repositoryId"] != repository_id(root).to_string()
                || close["state"] != "closed"
                || close["decisionState"] != "confirmed"
                || !super::close_decision_is_valid_for_status(
                    root,
                    work_item_id,
                    &repository_id(root).to_string(),
                )
            {
                return Err(state_error(
                    &path,
                    "frozen usage close decision identity or authority is invalid",
                ));
            }
            let has_report = close.get("finalReport").is_some();
            let has_digest = close.get("finalReportDigest").is_some();
            let has_cutoff = close.get("usageCutoff").is_some();
            let historical_shape = match (has_report, has_digest, has_cutoff) {
                (false, false, false) | (true, true, false) if !prior_usage_claim => true,
                (true, true, true) => false,
                _ => {
                    return Err(state_error(
                        &path,
                        "frozen usage close report, digest, and cutoff must be present together",
                    ));
                }
            };
            if let Some(final_report_value) = close.get("finalReport") {
                let report: TaskOutcomeReport = serde_json::from_value(final_report_value.clone())
                    .map_err(|error| {
                        state_error(&path, format!("invalid close final report: {error}"))
                    })?;
                if report.work_item_id != work_item_id
                    || report.bindings.work_item_id != work_item_id
                    || report.bindings.repository_id != repository_id(root).to_string()
                {
                    return Err(state_error(
                        &path,
                        "frozen usage close report identity differs",
                    ));
                }
                final_report = Some(report.clone());
                let observed_digest = cockpit_protocol::digest_json(final_report_value)
                    .map_err(|error| state_error(&path, error.to_string()))?;
                if close["finalReportDigest"] != observed_digest.to_string() {
                    return Err(state_error(
                        &path,
                        "frozen usage close report digest differs",
                    ));
                }
                if let Some(summary) = report.usage.as_ref() {
                    if !has_cutoff
                        || close["usageCutoff"] != summary.cutoff
                        || summary.work_item_id != work_item_id
                    {
                        return Err(state_error(
                            &path,
                            "frozen usage close report digest or cutoff differs",
                        ));
                    }
                    if let Some(finished) = finish_bound_usage.as_ref() {
                        if summary != finished {
                            return Err(state_error(
                                &path,
                                "close usage differs from the verified finish snapshot",
                            ));
                        }
                    } else {
                        validate_frozen_usage_snapshot(root, summary)?;
                    }
                    close_usage = Some(summary.clone());
                } else if !historical_shape {
                    return Err(state_error(
                        &path,
                        "frozen usage close report has no usage summary",
                    ));
                }
            }
            if historical_shape {
                let observed = query_work_item_usage_unchecked(root, work_item_id, None, None)?;
                if !observed.receipt_refs.is_empty() {
                    return Err(state_error(
                        &path,
                        "frozen usage receipts cannot be downgraded to a historical close",
                    ));
                }
            }
        }
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(source) => return Err(read_error(&path, source)),
    }
    Ok(ValidatedFrozenUsage {
        usage: close_usage.or(finish_bound_usage),
        final_report,
    })
}

fn checked_sum(total: Option<u64>, next: Option<u64>, first: bool) -> Result<Option<u64>, ()> {
    if first {
        return Ok(next);
    }
    match (total, next) {
        (Some(total), Some(next)) => total.checked_add(next).map(Some).ok_or(()),
        _ => Ok(None),
    }
}

fn add_counts(
    counts: &mut UsageTokenCounts,
    request: &UsageRecordRequest,
    first: bool,
) -> Result<(), ()> {
    counts.input_tokens = checked_sum(counts.input_tokens, request.input_tokens, first)?;
    counts.output_tokens = checked_sum(counts.output_tokens, request.output_tokens, first)?;
    counts.cached_input_tokens = checked_sum(
        counts.cached_input_tokens,
        request.cached_input_tokens,
        first,
    )?;
    counts.reasoning_tokens =
        checked_sum(counts.reasoning_tokens, request.reasoning_tokens, first)?;
    Ok(())
}

fn summarize(
    root: &Path,
    work_item_id: &str,
    cutoff: String,
    reported_model: Option<&str>,
    records: &[(UsageReceipt, UsageReceiptRef)],
) -> Result<UsageSummary, ObserverError> {
    let cutoff_time = DateTime::parse_from_rfc3339(&cutoff)
        .map_err(|_| state_error(root, "usage cutoff must be RFC3339 with offset"))?;
    let mut summary = UsageSummary::unknown(work_item_id, cutoff, "no_usage_receipts");
    let mut groups: BTreeMap<(Option<String>, String, String), UsageSubtotal> = BTreeMap::new();
    let mut count = 0_u64;
    let mut counts_unknown = false;
    let mut known_sums = [0_u64; 4];
    for (receipt, reference) in records {
        if receipt.request.work_item_id != work_item_id
            || reported_model
                .is_some_and(|model| receipt.request.reported_model.as_deref() != Some(model))
            || DateTime::parse_from_rfc3339(&receipt.received_at)
                .expect("validated receipt timestamp")
                > cutoff_time
        {
            continue;
        }
        let request = &receipt.request;
        if request.source_kind == UsageSourceKind::AgentEstimate {
            summary.agent_estimates.push(UsageTokenCounts {
                input_tokens: request.input_tokens,
                output_tokens: request.output_tokens,
                cached_input_tokens: request.cached_input_tokens,
                reasoning_tokens: request.reasoning_tokens,
            });
            summary.receipt_refs.push(reference.clone());
            continue;
        }
        for (sum, value) in known_sums.iter_mut().zip([
            request.input_tokens,
            request.output_tokens,
            request.cached_input_tokens,
            request.reasoning_tokens,
        ]) {
            if let Some(value) = value {
                *sum = sum
                    .checked_add(value)
                    .ok_or_else(|| state_error(root, "usage known token sum overflows"))?;
            }
        }
        add_counts(&mut summary.totals, request, count == 0)
            .map_err(|_| state_error(root, "usage token totals overflow"))?;
        count = count
            .checked_add(1)
            .ok_or_else(|| state_error(root, "usage record count overflow"))?;
        let key = (
            request.reported_model.clone(),
            request.role.clone(),
            request.phase.clone(),
        );
        let subtotal = groups.entry(key.clone()).or_insert_with(|| UsageSubtotal {
            reported_model: key.0,
            configured_models: Vec::new(),
            source_kinds: Vec::new(),
            model_assurance: receipt.model_assurance,
            token_assurance: receipt.token_assurance,
            role: key.1,
            phase: key.2,
            record_count: 0,
            counts: UsageTokenCounts::default(),
        });
        if let Some(configured) = request.configured_model.as_ref()
            && !subtotal.configured_models.contains(configured)
        {
            subtotal.configured_models.push(configured.clone());
            subtotal.configured_models.sort();
        }
        if !subtotal.source_kinds.contains(&request.source_kind) {
            subtotal.source_kinds.push(request.source_kind);
            subtotal.source_kinds.sort();
        }
        if subtotal.model_assurance != receipt.model_assurance {
            subtotal.model_assurance = UsageAssurance::Unknown;
        }
        if subtotal.token_assurance != receipt.token_assurance {
            subtotal.token_assurance = UsageAssurance::Unknown;
        }
        add_counts(&mut subtotal.counts, request, subtotal.record_count == 0)
            .map_err(|_| state_error(root, "usage subtotal overflows"))?;
        subtotal.record_count = subtotal
            .record_count
            .checked_add(1)
            .ok_or_else(|| state_error(root, "usage subtotal count overflow"))?;
        counts_unknown |= request.input_tokens.is_none()
            || request.output_tokens.is_none()
            || request.cached_input_tokens.is_none()
            || request.reasoning_tokens.is_none();
        summary.receipt_refs.push(reference.clone());
    }
    if count > 0 {
        summary.coverage = UsageCoverage::Partial;
        summary.unknown_reasons = vec!["caller_reported_usage_only".into()];
        if counts_unknown {
            summary.unknown_reasons.push("token_count_unknown".into());
        }
        summary.subtotals = groups.into_values().collect();
    } else if !summary.agent_estimates.is_empty() {
        summary.unknown_reasons = vec!["agent_estimates_only".into()];
    }
    Ok(summary)
}

pub fn record_work_item_usage(
    root: &Path,
    request: &UsageRecordRequest,
    runtime: &RuntimeContext,
) -> Result<UsageReceipt, ObserverError> {
    record_usage_from_source(root, request, runtime, |_| Ok(request.clone()))
}

pub(super) fn record_usage_from_source(
    root: &Path,
    context: &UsageRecordRequest,
    runtime: &RuntimeContext,
    resolve: impl FnOnce(&[u8]) -> Result<UsageRecordRequest, ObserverError>,
) -> Result<UsageReceipt, ObserverError> {
    let request = context;
    let root = fs::canonicalize(root).map_err(|source| read_error(root, source))?;
    request
        .validate()
        .map_err(|message| state_error(&root, message))?;
    if request.repository_id != repository_id(&root).to_string() {
        return Err(state_error(&root, "usage repository identity mismatch"));
    }
    if request.source_observed_at.is_some() {
        return Err(state_error(
            &root,
            "caller sourceObservedAt has no trusted adapter provenance",
        ));
    }
    let _lifecycle_lock = acquire_lifecycle_lock(&root, &request.work_item_id)?;
    require_current_action_admission(&root, &request.work_item_id, "record_usage", runtime)?;
    let _ = validate_existing_frozen_usage_snapshots(&root, &request.work_item_id)?;
    let evidence = super::registered_worktree_evidence::read_registered_worktree_file_bounded(
        &root,
        &request.evidence_ref,
        MAX_USAGE_EVIDENCE_BYTES,
    )
    .map_err(|message| state_error(&root.join(&request.evidence_ref), message))?;
    if Digest::sha256_bytes(&evidence) != request.evidence_digest {
        return Err(state_error(
            &root.join(&request.evidence_ref),
            "usage evidence is too large or its digest differs from observed bytes",
        ));
    }
    let resolved = resolve(&evidence)?;
    resolved
        .validate()
        .map_err(|message| state_error(&root, message))?;
    if resolved.repository_id != context.repository_id
        || resolved.work_item_id != context.work_item_id
        || resolved.evidence_ref != context.evidence_ref
        || resolved.evidence_digest != context.evidence_digest
        || resolved.actor != context.actor
        || resolved.configured_model != context.configured_model
        || resolved.role != context.role
        || resolved.phase != context.phase
        || resolved.source_kind != context.source_kind
        || resolved.unit != context.unit
        || resolved.source_observed_at.is_some()
    {
        return Err(state_error(
            &root,
            "resolved usage source context differs from admission",
        ));
    }
    let request = &resolved;
    let ai = usage_ai_directory(&root)?;
    let lock = usage_lock(&root, &ai, true)?;
    lock.lock()
        .map_err(|source| read_error(&root.join(".ai/locks/usage.lock"), source))?;
    let usage = usage_directory(&root, &ai, true)?.expect("created usage directory");
    let records = receipt_records(&root, &usage)?;
    if let Some((existing, _)) = records
        .iter()
        .find(|(receipt, _)| receipt.request.source_event_id == request.source_event_id)
    {
        if existing.request.work_item_id == request.work_item_id && existing.request == *request {
            return Ok(existing.clone());
        }
        return Err(state_error(
            &root.join(".ai/evidence/usage"),
            "usage source event is bound to different content, source kind, or Work Item",
        ));
    }
    if records.iter().any(|(receipt, _)| {
        receipt.request.work_item_id == request.work_item_id
            && receipt.request.unit != request.unit
            && receipt.request.source_kind != UsageSourceKind::AgentEstimate
            && request.source_kind != UsageSourceKind::AgentEstimate
    }) {
        return Err(state_error(
            &root.join(".ai/evidence/usage"),
            "mixed invocation and turn units could overlap within one Work Item",
        ));
    }
    let mut prospective = UsageReceipt {
        schema_version: USAGE_SCHEMA_VERSION,
        receipt_id: Digest::sha256_bytes(b"pending usage receipt identity"),
        request: request.clone(),
        received_at: now_nanos(),
        source_observed_at: None,
        model_assurance: receipt_assurance(request).0,
        token_assurance: receipt_assurance(request).1,
    };
    prospective.receipt_id = receipt_identity(&prospective);
    let mut candidate = records.clone();
    candidate.push((
        prospective.clone(),
        UsageReceiptRef {
            path: String::new(),
            digest: Digest::sha256_bytes(b"pending usage receipt"),
        },
    ));
    summarize(
        &root,
        &request.work_item_id,
        prospective.received_at.clone(),
        None,
        &candidate,
    )?;
    let work_item_path = root.join(".ai/evidence/usage").join(&request.work_item_id);
    let work_item = create_and_open_cap_directory(&usage, &request.work_item_id, &work_item_path)?;
    let name = receipt_name(request);
    let path = work_item_path.join(&name);
    let bytes = serde_json::to_vec_pretty(&prospective)
        .map_err(|error| state_error(&path, error.to_string()))?;
    write_immutable_sidecar(&work_item, &name, &path, &bytes)?;
    Ok(prospective)
}

pub fn read_work_item_usage(
    root: &Path,
    work_item_id: &str,
    cutoff: Option<&str>,
) -> Result<UsageSummary, ObserverError> {
    query_work_item_usage(root, work_item_id, cutoff, None)
}

pub fn query_work_item_usage(
    root: &Path,
    work_item_id: &str,
    cutoff: Option<&str>,
    reported_model: Option<&str>,
) -> Result<UsageSummary, ObserverError> {
    validate_work_item_id(work_item_id)?;
    if reported_model.is_some_and(str::is_empty) {
        return Err(state_error(root, "reported model filter is empty"));
    }
    let root = fs::canonicalize(root).map_err(|source| read_error(root, source))?;
    let _ = validate_existing_frozen_usage_snapshots(&root, work_item_id)?;
    query_work_item_usage_unchecked(&root, work_item_id, cutoff, reported_model)
}

fn query_work_item_usage_unchecked(
    root: &Path,
    work_item_id: &str,
    cutoff: Option<&str>,
    reported_model: Option<&str>,
) -> Result<UsageSummary, ObserverError> {
    let ai = usage_ai_directory(root)?;
    let Some(usage) = usage_directory(root, &ai, false)? else {
        let cutoff = cutoff.map(str::to_owned).unwrap_or_else(now_nanos);
        DateTime::parse_from_rfc3339(&cutoff)
            .map_err(|_| state_error(root, "usage cutoff must be RFC3339 with offset"))?;
        return Ok(UsageSummary::unknown(
            work_item_id,
            cutoff,
            "no_usage_receipts",
        ));
    };
    let lock = usage_lock(root, &ai, false)?;
    fs::File::lock_shared(&lock)
        .map_err(|source| read_error(&root.join(".ai/locks/usage.lock"), source))?;
    let cutoff = cutoff.map(str::to_owned).unwrap_or_else(now_nanos);
    let records = receipt_records(root, &usage)?;
    summarize(root, work_item_id, cutoff, reported_model, &records)
}

pub fn read_work_item_usage_receipts(
    root: &Path,
    work_item_id: &str,
    cutoff: Option<&str>,
) -> Result<Vec<UsageReceipt>, ObserverError> {
    validate_work_item_id(work_item_id)?;
    let root = fs::canonicalize(root).map_err(|source| read_error(root, source))?;
    let _ = validate_existing_frozen_usage_snapshots(&root, work_item_id)?;
    let cutoff = cutoff.map(str::to_owned).unwrap_or_else(now_nanos);
    let cutoff_time = DateTime::parse_from_rfc3339(&cutoff)
        .map_err(|_| state_error(&root, "usage cutoff must be RFC3339 with offset"))?;
    let ai = usage_ai_directory(&root)?;
    let Some(usage) = usage_directory(&root, &ai, false)? else {
        return Ok(Vec::new());
    };
    let lock = usage_lock(&root, &ai, false)?;
    fs::File::lock_shared(&lock)
        .map_err(|source| read_error(&root.join(".ai/locks/usage.lock"), source))?;
    let records = receipt_records(&root, &usage)?;
    Ok(records
        .into_iter()
        .filter(|(receipt, _)| {
            receipt.request.work_item_id == work_item_id
                && DateTime::parse_from_rfc3339(&receipt.received_at)
                    .expect("validated receipt timestamp")
                    <= cutoff_time
        })
        .map(|(receipt, _)| receipt)
        .collect())
}

pub(super) fn all_usage_receipts(
    root: &Path,
) -> Result<Vec<(UsageReceipt, UsageReceiptRef)>, ObserverError> {
    let ai = usage_ai_directory(root)?;
    let Some(usage) = usage_directory(root, &ai, false)? else {
        return Ok(Vec::new());
    };
    let lock = usage_lock(root, &ai, false)?;
    fs::File::lock_shared(&lock)
        .map_err(|source| read_error(&root.join(".ai/locks/usage.lock"), source))?;
    let records = receipt_records(root, &usage)?;
    drop(lock);
    let work_items = records
        .iter()
        .map(|(receipt, _)| receipt.request.work_item_id.as_str())
        .collect::<std::collections::BTreeSet<_>>();
    for work_item_id in work_items {
        let _ = validate_existing_frozen_usage_snapshots(root, work_item_id)?;
    }
    Ok(records)
}

#[cfg(test)]
mod lifecycle_clock_tests {
    use super::*;
    use cockpit_core::Digest;
    use cockpit_protocol::{AuditQueryFilters, RuntimeContext};
    use std::{collections::VecDeque, process::Command};

    #[test]
    fn injectable_lifecycle_clock_keeps_same_second_order_and_utc() {
        let first = "2026-10-07T08:00:00.000000001Z"
            .parse::<DateTime<Utc>>()
            .expect("first");
        let second = "2026-10-07T08:00:00.000000002Z"
            .parse::<DateTime<Utc>>()
            .expect("second");
        assert_eq!(
            lifecycle_time_with(|| first),
            "2026-10-07T08:00:00.000000001Z"
        );
        assert_eq!(
            lifecycle_time_with(|| second),
            "2026-10-07T08:00:00.000000002Z"
        );
    }

    #[test]
    fn injected_clock_drives_real_lifecycle_transitions_and_negative_wall_is_unknown() {
        for (close, expected_wall) in [
            ("2026-10-07T08:00:00.000000004Z", Some(0)),
            ("2026-10-07T08:00:00.000000001Z", None),
        ] {
            let directory = tempfile::tempdir().expect("repository");
            assert!(
                Command::new("git")
                    .args(["init", "-q"])
                    .current_dir(directory.path())
                    .status()
                    .expect("git init")
                    .success()
            );
            assert!(
                Command::new("git")
                    .args([
                        "-c",
                        "user.name=Test",
                        "-c",
                        "user.email=test@example.invalid",
                        "commit",
                        "--quiet",
                        "--allow-empty",
                        "-m",
                        "fixture baseline",
                    ])
                    .current_dir(directory.path())
                    .status()
                    .expect("git commit baseline")
                    .success()
            );
            crate::attach(directory.path()).expect("attach");
            let id = "WI-INJECTED-LIFECYCLE";
            let samples = [
                "2026-10-07T08:00:00.000000002Z",
                "2026-10-07T08:00:00.000000003Z",
                "2026-10-07T08:00:00.000000003Z",
                close,
            ]
            .into_iter()
            .map(|time| time.parse::<DateTime<Utc>>().expect("UTC sample"))
            .collect::<VecDeque<_>>();
            let mut samples = samples;
            with_lifecycle_test_clock(
                move || samples.pop_front().expect("one read per transition"),
                || {
                    crate::start_work_item_with_options(
                        directory.path(),
                        id,
                        "clock",
                        "clock",
                        &[".ai/**".into()],
                        &crate::WorkItemStartOptions {
                            authority: "authorized".into(),
                            ..Default::default()
                        },
                    )
                    .expect("start");
                    let contract = directory
                        .path()
                        .join(format!(".ai/work-items/active/{id}.contract.json"));
                    crate::preflight_work_item(directory.path(), &contract).expect("preflight");
                    crate::checkpoint_work_item(directory.path(), id).expect("checkpoint");
                    crate::record_verification(
                        directory.path(),
                        id,
                        &serde_json::json!({"passed":true,"nodesPlanned":1}),
                        "1.0.1-test",
                        &Digest::sha256_bytes(b"test runtime"),
                    )
                    .expect("verification");
                    crate::finish_work_item(directory.path(), id).expect("finish");
                    crate::archive_work_item(directory.path(), id).expect("archive");
                    crate::close_work_item_with_decision(directory.path(), id, "approved")
                        .expect("close");
                },
            );
            let runtime = RuntimeContext {
                runtime_version: "1.0.1-test".into(),
                protocol_version: cockpit_protocol::PROTOCOL_VERSION,
                runtime_digest: Digest::sha256_bytes(b"audit clock test"),
            };
            let page = crate::query_audit_events(
                directory.path(),
                &runtime,
                &AuditQueryFilters {
                    work_item_id: Some(id.into()),
                    ..Default::default()
                },
            )
            .expect("read real lifecycle facts");
            for (event, expected) in [
                ("work_item_started", "2026-10-07T08:00:00.000000002Z"),
                ("work_item_finished", "2026-10-07T08:00:00.000000003Z"),
                ("work_item_archived", "2026-10-07T08:00:00.000000003Z"),
                ("work_item_closed", close),
            ] {
                let item = page
                    .items
                    .iter()
                    .find(|item| item.event_type == event)
                    .expect(event);
                assert_eq!(item.recorded_at.as_deref(), Some(expected));
                assert_eq!(item.occurred_at.as_deref(), Some(expected));
            }
            assert_eq!(
                page.items
                    .iter()
                    .find(|item| item.event_type == "work_item_closed")
                    .expect("close")
                    .wall_elapsed_ms,
                expected_wall
            );
            let input =
                crate::outcome_render_input(directory.path(), id).expect("guarded closed Outcome");
            let handoff = crate::render_human_outcome_with_timezone(
                directory.path(),
                &input,
                &runtime,
                "en",
                crate::OutcomeRenderView::Summary,
                "Asia/Tokyo",
            )
            .expect("same-generation closed timezone handoff");
            assert!(handoff.contains("Time zone: Asia/Tokyo"));
            assert!(handoff.contains("close: 2026-10-07T17:00:00."));
            assert!(handoff.contains(if expected_wall.is_none() {
                "wall elapsed (includes waiting): unknown"
            } else {
                "wall elapsed (includes waiting): 0 ms"
            }));
        }
    }
}
