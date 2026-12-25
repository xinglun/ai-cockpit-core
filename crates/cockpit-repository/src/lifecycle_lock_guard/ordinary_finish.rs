use super::*;
use cockpit_core::ActiveWorkItemSummaryState as SummaryState;
use serde::{Deserialize, Serialize};

#[path = "ordinary_finish_rule.rs"]
mod rule;

use super::batch_ledger_publication_rule::ordinary_finish_observation_mode;

enum OldFinishWrite {
    Hold,
    RetireCommittedIntent,
    ReadCommitted,
    CommitPendingSummary,
}

const FILES: [&str; 5] = [
    "task-report.json",
    "task-report.md",
    "outcome.json",
    "events.jsonl",
    "summary.json",
];
const FILE_LIMIT: u64 = MAX_EXTERNAL_EVIDENCE_BYTES as u64;
const PLAN_LIMIT: u64 = 8 * FILE_LIMIT;
const PREDECESSOR_CHANGED: &str = "ordinary_finish_predecessor_changed";
const INCOMPATIBLE_PREFIX: &str = "ordinary_finish_publication_prefix_unconfirmed";
pub(crate) const INVALIDATED: &str =
    "ordinary_finish_invalidated: preserve the original evidence and start a fresh Work Item";
const INVALIDATION_RECORD_LIMIT: u64 = 4096;

pub(crate) fn predecessor_changed(error: &ObserverError) -> bool {
    matches!(error, ObserverError::State { message, .. }
        if message == PREDECESSOR_CHANGED || message.strip_prefix(PREDECESSOR_CHANGED).is_some_and(|tail| tail.starts_with(": ")))
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Output {
    before: Option<Digest>,
    bytes: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Plan {
    schema_version: u32,
    repository: String,
    work_item: String,
    lock: [u64; 2],
    active: [u64; 2],
    contract: Digest,
    head: String,
    source: Digest,
    evidence: Digest,
    runtime_version: String,
    runtime_digest: Digest,
    receipt_time: String,
    event_time: String,
    event_prefix_len: Option<usize>,
    outputs: [Output; 5],
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(crate) enum Observation {
    Absent,
    Pending,
    Complete,
    Invalidated,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Invalidation {
    schema_version: u32,
    plan_digest: Digest,
    retained: [Option<Digest>; 5],
}

struct PlanArea {
    dir: Dir,
    path: PathBuf,
    name: String,
}

struct Active {
    dir: Dir,
    path: PathBuf,
}

fn error(path: &Path, message: &str) -> ObserverError {
    ObserverError::State {
        path: path.into(),
        message: message.into(),
    }
}

fn optional(
    dir: &Dir,
    name: &str,
    path: &Path,
    limit: u64,
) -> Result<Option<Vec<u8>>, ObserverError> {
    match legacy_closeout_source::read_regular_cap_bounded(dir, name, path, limit) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(ObserverError::Read { source, .. })
            if source.kind() == std::io::ErrorKind::NotFound =>
        {
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

fn plan_area(subject: &LockedSubject, create: bool) -> Result<Option<PlanArea>, ObserverError> {
    let locks = &subject.verification.directory;
    let owner = subject.root.join(".ai/locks");
    let name = format!(".{}.ordinary-finish.json", subject.work_item_id);
    let (dir, path) = if create {
        private_records(&subject.root, locks, &owner)?
    } else {
        let path = owner.join(PRIVATE_RECORDS);
        let Some(dir) =
            evidence_store::open_optional_cap_directory_nofollow(locks, PRIVATE_RECORDS, &path)?
        else {
            return Ok(None);
        };
        (dir, path)
    };
    Ok(Some(PlanArea {
        dir,
        path: path.join(&name),
        name,
    }))
}

impl Active {
    fn open(subject: &LockedSubject) -> Result<Self, ObserverError> {
        let root = subject.pinned_root.directory()?;
        let ai_path = subject.root.join(".ai");
        let ai = open_cap_directory_nofollow_strict(&root, ".ai", &ai_path)?;
        let items_path = ai_path.join("work-items");
        let items = open_cap_directory_nofollow_strict(&ai, "work-items", &items_path)?;
        let path = items_path.join("active");
        let dir = open_cap_directory_nofollow_strict(&items, "active", &path)?;
        Ok(Self { dir, path })
    }

    fn read(&self, name: &str) -> Result<Option<Vec<u8>>, ObserverError> {
        optional(&self.dir, name, &self.path.join(name), FILE_LIMIT)
    }
}

fn subject_active(subject: &LockedSubject, plan: &Plan) -> Result<Active, ObserverError> {
    subject.require_subject(&subject.root, &subject.work_item_id)?;
    let active = Active::open(subject)?;
    if plan.schema_version != 1
        || subject.repository_id != plan.repository
        || subject.work_item_id != plan.work_item
        || subject.lock_identity != plan.lock
        || legacy_closeout_source::directory_identity(&active.path, &active.dir)? != plan.active
        || chrono::DateTime::parse_from_rfc3339(&plan.receipt_time).is_err()
        || plan
            .outputs
            .iter()
            .any(|output| output.bytes.len() as u64 > FILE_LIMIT)
    {
        return Err(error(
            &active.path,
            "ordinary_finish_publication_identity_unconfirmed",
        ));
    }
    Ok(active)
}

fn read(subject: &LockedSubject) -> Result<Option<(PlanArea, Vec<u8>, Plan)>, ObserverError> {
    let Some(area) = plan_area(subject, false)? else {
        return Ok(None);
    };
    let Some(bytes) = optional(&area.dir, &area.name, &area.path, PLAN_LIMIT)? else {
        require_no_unbound_invalidation(
            &area.dir,
            area.path
                .parent()
                .expect("plan path belongs to private records"),
            &subject.work_item_id,
        )?;
        return Ok(None);
    };
    let value = super::super::parse_governance_json(&area.path, &bytes)?;
    let plan = serde_json::from_value(value)
        .map_err(|_| error(&area.path, "ordinary_finish_publication_record_invalid"))?;
    Ok(Some((area, bytes, plan)))
}

fn name(id: &str, index: usize) -> String {
    format!("{id}.{}", FILES[index])
}

fn output_matches(active: &Active, plan: &Plan) -> Result<[bool; 5], ObserverError> {
    let mut done = [false; 5];
    let mut gap = false;
    for (index, output) in plan.outputs.iter().enumerate() {
        let filename = name(&plan.work_item, index);
        let observed = active.read(&filename)?;
        let (next_gap, after) = rule::finish_prefix_step!(
            gap,
            observed.as_deref(),
            output.bytes.as_bytes(),
            observed.as_deref().map(Digest::sha256_bytes),
            output.before
        )
        .ok_or_else(|| error(&active.path.join(filename), INCOMPATIBLE_PREFIX))?;
        done[index] = after;
        gap = next_gap;
    }
    Ok(done)
}

fn retained_outputs(active: &Active, wi: &str) -> Result<[Option<Digest>; 5], ObserverError> {
    let mut retained = [const { None }; 5];
    for (index, digest) in retained.iter_mut().enumerate() {
        *digest = active
            .read(&name(wi, index))?
            .as_deref()
            .map(Digest::sha256_bytes);
    }
    Ok(retained)
}

fn invalidation_name(wi: &str) -> String {
    format!(".{wi}.ordinary-finish.invalidated.json")
}

fn require_no_unbound_invalidation(
    records: &Dir,
    path: &Path,
    wi: &str,
) -> Result<(), ObserverError> {
    let name = invalidation_name(wi);
    let marker = path.join(&name);
    match records.symlink_metadata(&name) {
        Err(source) if source.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(source) => Err(ObserverError::Read {
            path: marker,
            source,
        }),
        Ok(_) => Err(error(
            &marker,
            "ordinary_finish_invalidation_binding_unconfirmed",
        )),
    }
}

fn require_no_finish_record_without_lock(root: &Path, wi: &str) -> Result<(), ObserverError> {
    let pinned = legacy_closeout_source::PinnedRoot::open(root)?;
    let mut dir = pinned.directory()?;
    let mut path = root.to_path_buf();
    for name in [".ai", "locks", PRIVATE_RECORDS] {
        path.push(name);
        let Some(next) = evidence_store::open_optional_cap_directory_nofollow(&dir, name, &path)?
        else {
            return Ok(());
        };
        dir = next;
    }
    let marker = invalidation_name(wi);
    let plan = format!(".{wi}.ordinary-finish.json");
    let exists = |name: &str| match dir.symlink_metadata(name) {
        Err(source) if source.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(source) => Err(ObserverError::Read {
            path: path.join(name),
            source,
        }),
        Ok(_) => Ok(true),
    };
    let terminal_present = exists(&marker)?;
    let plan_present = exists(&plan)?;
    if rule::unbound_finish_record_present!(plan_present, terminal_present) {
        let record = if terminal_present { marker } else { plan };
        return Err(error(
            &path.join(record),
            "ordinary_finish_publication_identity_unconfirmed",
        ));
    }
    Ok(())
}

fn has_invalidation(
    area: &PlanArea,
    original_plan: &[u8],
    active: &Active,
    wi: &str,
) -> Result<bool, ObserverError> {
    let name = invalidation_name(wi);
    let path = area.path.with_file_name(&name);
    let Some(bytes) = optional(&area.dir, &name, &path, INVALIDATION_RECORD_LIMIT)? else {
        return Ok(false);
    };
    let invalidation: Invalidation =
        serde_json::from_value(super::super::parse_governance_json(&path, &bytes)?)
            .map_err(|_| error(&path, "ordinary_finish_invalidation_record_invalid"))?;
    if invalidation.schema_version != 1
        || invalidation.plan_digest != Digest::sha256_bytes(original_plan)
        || invalidation.retained != retained_outputs(active, wi)?
    {
        return Err(error(
            &path,
            "ordinary_finish_invalidation_evidence_changed",
        ));
    }
    Ok(true)
}

pub(crate) fn invalidate_irreconcilable_prefix(
    guard: &LifecycleLockGuard,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
) -> Result<(), ObserverError> {
    let subject = &guard.0;
    let Some((area, plan_bytes, plan)) = read(subject)? else {
        return Ok(());
    };
    let active = subject_active(subject, &plan)?;
    if has_invalidation(&area, &plan_bytes, &active, &plan.work_item)? {
        return Err(error(&area.path, INVALIDATED));
    }
    if !matches!(
        output_matches(&active, &plan),
        Err(ObserverError::State { message, .. }) if message == INCOMPATIBLE_PREFIX
    ) {
        return Ok(());
    }
    let summary_name = name(&plan.work_item, 4);
    let summary_path = active.path.join(&summary_name);
    let Some(summary) = active.read(&summary_name)? else {
        return Err(error(&summary_path, INCOMPATIBLE_PREFIX));
    };
    let value = super::super::parse_governance_json(&summary_path, &summary)?;
    if value["state"].as_str() != Some(SummaryState::Checkpointed.as_str())
        || value["workItemId"] != plan.work_item
        || value["repositoryId"] != plan.repository
    {
        return Err(error(&summary_path, INCOMPATIBLE_PREFIX));
    }
    let retained = retained_outputs(&active, &plan.work_item)?;
    if retained[4] != Some(Digest::sha256_bytes(&summary)) {
        return Err(error(&summary_path, INCOMPATIBLE_PREFIX));
    }
    plan.current(subject, &active, runtime)?;
    let path = active
        .path
        .join(format!("{}.contract.json", plan.work_item));
    let contract = super::super::read_contract(&path)?;
    let snapshot = cockpit_git::GitRepository::discover(&subject.root)
        .and_then(|git| git.snapshot())
        .map_err(|_| error(&area.path, "ordinary_finish_source_unavailable"))?;
    if super::super::snapshot_digest(&snapshot)? != plan.source
        || super::super::verification_evidence_state(
            &subject.root,
            &contract,
            &snapshot,
            false,
            Some(runtime),
        )? != super::super::EvidenceState::Complete
    {
        return Err(error(&area.path, INCOMPATIBLE_PREFIX));
    }
    super::super::task_authorization::require_task_caller(
        &subject.root,
        &plan.work_item,
        "finish",
        runtime,
        caller,
    )?;
    if optional(&area.dir, &area.name, &area.path, PLAN_LIMIT)?.as_deref() != Some(&plan_bytes)
        || retained != retained_outputs(&active, &plan.work_item)?
        || !matches!(
            output_matches(&active, &plan),
            Err(ObserverError::State { message, .. }) if message == INCOMPATIBLE_PREFIX
        )
    {
        return Err(error(&area.path, INCOMPATIBLE_PREFIX));
    }
    let receipt = Invalidation {
        schema_version: 1,
        plan_digest: Digest::sha256_bytes(&plan_bytes),
        retained,
    };
    let name = invalidation_name(&plan.work_item);
    let path = area.path.with_file_name(&name);
    let bytes = serde_json::to_vec(&receipt)
        .map_err(|_| error(&path, "ordinary_finish_invalidation_record_invalid"))?;
    evidence_store::write_cap_immutable(&area.dir, &name, &path, &bytes)?;
    Err(error(&path, INVALIDATED))
}

pub(super) fn competing(subject: &LockedSubject) -> Result<(), ObserverError> {
    let Some((area, original, plan)) = read(subject)? else {
        return Ok(());
    };
    let active = subject_active(subject, &plan)?;
    let invalidated = has_invalidation(&area, &original, &active, &plan.work_item)?;
    let complete = !invalidated
        && output_matches(&active, &plan)?
            .into_iter()
            .all(|published| published);
    if !matches!(
        rule::old_finish_write_route!(invalidated, complete, false, false),
        OldFinishWrite::RetireCommittedIntent
    ) {
        return Err(error(
            &area.path,
            if invalidated {
                INVALIDATED
            } else {
                "ordinary_finish_publication_pending: resume the exact native finish"
            },
        ));
    }
    subject.require_subject(&subject.root, &subject.work_item_id)?;
    if optional(&area.dir, &area.name, &area.path, PLAN_LIMIT)?.as_deref() != Some(&original) {
        return Err(error(
            &area.path,
            "ordinary_finish_publication_record_changed",
        ));
    }
    area.dir
        .remove_file(&area.name)
        .map_err(|source| ObserverError::Read {
            path: area.path.clone(),
            source,
        })?;
    evidence_store::sync_cap_directory(&area.dir, &area.path)
}

pub(crate) fn observe(
    root: &Path,
    wi: &str,
    runtime: Option<&RuntimeContext>,
) -> Result<Observation, ObserverError> {
    observe_with_mode(root, wi, runtime, ordinary_finish_observation_mode!(false))
}

pub(crate) fn observe_for_status(
    root: &Path,
    wi: &str,
    runtime: Option<&RuntimeContext>,
) -> Result<Observation, ObserverError> {
    observe_with_mode(root, wi, runtime, ordinary_finish_observation_mode!(true))
}

fn observe_with_mode(
    root: &Path,
    wi: &str,
    runtime: Option<&RuntimeContext>,
    mode: ReadMode,
) -> Result<Observation, ObserverError> {
    let Some(subject) = shared_subject(root, wi, mode)? else {
        require_no_finish_record_without_lock(root, wi)?;
        return Ok(Observation::Absent);
    };
    let Some((area, original, plan)) = read(&subject)? else {
        return Ok(Observation::Absent);
    };
    let active = subject_active(&subject, &plan)?;
    if has_invalidation(&area, &original, &active, wi)? {
        return Ok(Observation::Invalidated);
    }
    let prefix = output_matches(&active, &plan);
    if prefix
        .as_ref()
        .is_ok_and(|done| done.iter().all(|complete| *complete))
    {
        return Ok(Observation::Complete);
    }
    if (prefix.is_ok()
        || matches!(&prefix, Err(ObserverError::State { message, .. }) if message == INCOMPATIBLE_PREFIX))
        && let Some(runtime) = runtime
    {
        let summary = active.read(&name(wi, 4))?;
        if summary.as_deref().map(Digest::sha256_bytes) == plan.outputs[4].before
            && summary.is_some()
            && native_contract_digest(&subject, &active)? == plan.contract
        {
            let contract =
                super::super::read_contract(&active.path.join(format!("{wi}.contract.json")))?;
            if super::super::task_authorization::task_authorization_projection(
                root, wi, &contract, runtime,
            )?
            .is_some_and(|task| task.state == "withdrawn" && task.grant_id.is_some())
            {
                return Ok(Observation::Invalidated);
            }
        }
    }
    prefix?;
    Ok(Observation::Pending)
}

pub(crate) fn selected(guard: &LifecycleLockGuard) -> Result<Option<Plan>, ObserverError> {
    Ok(read(&guard.0)?.map(|(_, _, plan)| plan))
}

fn evidence(
    subject: &LockedSubject,
    expected: Option<&serde_json::Value>,
) -> Result<Digest, ObserverError> {
    let root = subject.pinned_root.directory()?;
    let ai_path = subject.root.join(".ai");
    let ai = open_cap_directory_nofollow_strict(&root, ".ai", &ai_path)?;
    let path = ai_path.join("evidence");
    let dir = open_cap_directory_nofollow_strict(&ai, "evidence", &path)?;
    let name = format!("{}.verification.json", subject.work_item_id);
    let file = path.join(&name);
    let bytes = legacy_closeout_source::read_regular_cap_bounded(&dir, &name, &file, FILE_LIMIT)?;
    if let Some(expected) = expected
        && &super::super::parse_governance_json(&file, &bytes)? != expected
    {
        return Err(error(&file, "ordinary_finish_evidence_changed"));
    }
    Ok(Digest::sha256_bytes(&bytes))
}

fn native_contract_digest(
    subject: &LockedSubject,
    active: &Active,
) -> Result<Digest, ObserverError> {
    let name = format!("{}.contract.json", subject.work_item_id);
    let bytes = active
        .read(&name)?
        .ok_or_else(|| error(&active.path, "ordinary_finish_contract_missing"))?;
    super::super::parse_contract_document(&bytes, &active.path.join(name)).map(|doc| doc.digest)
}

fn event_bytes(
    path: &Path,
    original: Option<&[u8]>,
    events: &[TaskOutcomeEvent],
) -> Result<String, ObserverError> {
    let mut bytes = original.unwrap_or_default().to_vec();
    if !bytes.is_empty() && !bytes.ends_with(b"\n") {
        bytes.push(b'\n');
    }
    for event in events {
        serde_json::to_writer(&mut bytes, event)
            .map_err(|_| error(path, "ordinary_finish_event_encoding_failed"))?;
        bytes.push(b'\n');
    }
    String::from_utf8(bytes).map_err(|_| error(path, "ordinary_finish_event_encoding_failed"))
}

pub(crate) struct PlanInput<'a> {
    pub(crate) receipt_time: String,
    pub(crate) event_time: String,
    pub(crate) draft: [String; 4],
    pub(crate) events: Vec<TaskOutcomeEvent>,
    pub(crate) inspected: [Option<&'a [u8]>; 5],
    pub(crate) expected_contract: &'a Digest,
    pub(crate) expected_evidence: &'a serde_json::Value,
}

impl Plan {
    pub(crate) fn clocks(
        &self,
        path: &Path,
        summary: &serde_json::Value,
        evidence: &serde_json::Value,
    ) -> Result<(&str, &str), ObserverError> {
        let parse = |value: &str| chrono::DateTime::parse_from_rfc3339(value).ok();
        let (Some(finish), Some(event), Some(preflight), Some(verified)) = (
            parse(&self.receipt_time),
            parse(&self.event_time),
            summary["preflightAt"].as_str().and_then(parse),
            evidence["createdAt"].as_str().and_then(parse),
        ) else {
            return Err(error(path, "ordinary_finish_publication_clock_unconfirmed"));
        };
        if finish.timestamp() < preflight.timestamp()
            || finish.timestamp() < verified.timestamp()
            || event.timestamp() < finish.timestamp()
            || event.timestamp() > chrono::Utc::now().timestamp()
            || finish.timestamp() > chrono::Utc::now().timestamp()
        {
            return Err(error(path, "ordinary_finish_publication_clock_unconfirmed"));
        }
        Ok((&self.receipt_time, &self.event_time))
    }

    pub(crate) fn original_events<'a>(
        &self,
        path: &Path,
        current: Option<&'a [u8]>,
    ) -> Result<Option<&'a [u8]>, ObserverError> {
        let result = match self.event_prefix_len {
            None => None,
            Some(length) => Some(
                current
                    .and_then(|bytes| bytes.get(..length))
                    .ok_or_else(|| error(path, "ordinary_finish_event_prefix_unconfirmed"))?,
            ),
        };
        if result.map(Digest::sha256_bytes) != self.outputs[3].before {
            return Err(error(path, "ordinary_finish_event_prefix_unconfirmed"));
        }
        Ok(result)
    }

    pub(crate) fn validate_native_output(
        &self,
        path: &Path,
        draft: &[String; 4],
        original_events: Option<&[u8]>,
        events: &[TaskOutcomeEvent],
    ) -> Result<(), ObserverError> {
        let [report, markdown, outcome, summary] = draft;
        let events = event_bytes(path, original_events, events)?;
        let recreated = [report, markdown, outcome, &events, summary];
        if !self
            .outputs
            .iter()
            .zip(recreated)
            .all(|(planned, native)| &planned.bytes == native)
        {
            return Err(error(path, "ordinary_finish_native_payload_mismatch"));
        }
        Ok(())
    }

    pub(crate) fn create(
        guard: &LifecycleLockGuard,
        runtime: &RuntimeContext,
        snapshot: &RepositorySnapshot,
        input: PlanInput<'_>,
    ) -> Result<Self, ObserverError> {
        let PlanInput {
            receipt_time,
            event_time,
            draft,
            events,
            inspected,
            expected_contract,
            expected_evidence,
        } = input;
        let subject = &guard.0;
        subject.require_subject(&subject.root, &subject.work_item_id)?;
        #[cfg(test)]
        BEFORE_PLAN_OBSERVATION.with(|hook| {
            if let Some(hook) = hook.borrow_mut().take() {
                hook();
            }
        });
        let active = Active::open(subject)?;
        let mut outputs = Vec::with_capacity(FILES.len());
        let [report, markdown, outcome, summary] = draft;
        for (index, target) in [
            Some(report),
            Some(markdown),
            Some(outcome),
            None,
            Some(summary),
        ]
        .into_iter()
        .enumerate()
        {
            let filename = name(&subject.work_item_id, index);
            let previous = active
                .read(&filename)
                .map_err(|error| ObserverError::State {
                    path: active.path.join(&filename),
                    message: format!("{PREDECESSOR_CHANGED}: {error}"),
                })?;
            if previous.as_deref() != inspected[index] {
                return Err(error(&active.path.join(filename), PREDECESSOR_CHANGED));
            }
            let bytes = if let Some(value) = target {
                value
            } else {
                event_bytes(&active.path, inspected[3], &events)?
            };
            if bytes.len() as u64 > FILE_LIMIT {
                return Err(error(
                    &active.path,
                    "ordinary_finish_publication_budget_exceeded",
                ));
            }
            outputs.push(Output {
                before: previous.as_deref().map(Digest::sha256_bytes),
                bytes,
            });
        }
        let contract = native_contract_digest(subject, &active)?;
        let evidence = evidence(subject, Some(expected_evidence))?;
        if &contract != expected_contract {
            return Err(error(&active.path, "ordinary_finish_contract_changed"));
        }
        let plan = Self {
            schema_version: 1,
            repository: subject.repository_id.clone(),
            work_item: subject.work_item_id.clone(),
            lock: subject.lock_identity,
            active: legacy_closeout_source::directory_identity(&active.path, &active.dir)?,
            contract,
            head: snapshot
                .head
                .clone()
                .ok_or_else(|| error(&active.path, "ordinary_finish_requires_exact_head"))?,
            source: super::super::snapshot_digest(snapshot)?,
            evidence,
            runtime_version: runtime.runtime_version.clone(),
            runtime_digest: runtime.runtime_digest.clone(),
            receipt_time,
            event_time,
            event_prefix_len: inspected[3].map(<[u8]>::len),
            outputs: outputs
                .try_into()
                .map_err(|_| error(&active.path, "ordinary_finish_publication_record_invalid"))?,
        };
        let area = plan_area(subject, true)?.expect("private publication area initialized");
        let bytes = serde_json::to_vec(&plan)
            .map_err(|_| error(&area.path, "ordinary_finish_publication_record_invalid"))?;
        if bytes.len() as u64 > PLAN_LIMIT {
            return Err(error(
                &area.path,
                "ordinary_finish_publication_budget_exceeded",
            ));
        }
        subject.require_subject(&subject.root, &subject.work_item_id)?;
        evidence_store::write_cap_immutable(&area.dir, &area.name, &area.path, &bytes)?;
        Ok(plan)
    }

    fn current(
        &self,
        subject: &LockedSubject,
        active: &Active,
        runtime: &RuntimeContext,
    ) -> Result<(), ObserverError> {
        let snapshot = cockpit_git::GitRepository::discover(&subject.root)
            .and_then(|git| git.snapshot())
            .map_err(|_| error(&active.path, "ordinary_finish_source_unavailable"))?;
        if runtime.runtime_version != self.runtime_version
            || runtime.runtime_digest != self.runtime_digest
            || snapshot.head.as_deref() != Some(self.head.as_str())
            || super::super::snapshot_digest(&snapshot)? != self.source
            || native_contract_digest(subject, active)? != self.contract
            || evidence(subject, None)? != self.evidence
        {
            return Err(error(
                &active.path,
                "ordinary_finish_publication_source_changed",
            ));
        }
        Ok(())
    }

    pub(crate) fn replay_completed(
        &self,
        guard: &LifecycleLockGuard,
        runtime: &RuntimeContext,
    ) -> Result<LifecycleReceipt, ObserverError> {
        self.publish(guard, runtime, true, None)
    }

    pub(crate) fn publish_native(
        &self,
        guard: &LifecycleLockGuard,
        runtime: &RuntimeContext,
        caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
        draft: &[String; 4],
        original_events: Option<&[u8]>,
        events: &[TaskOutcomeEvent],
    ) -> Result<LifecycleReceipt, ObserverError> {
        self.validate_native_output(&guard.0.root, draft, original_events, events)?;
        self.publish(guard, runtime, false, caller)
    }

    fn publish(
        &self,
        guard: &LifecycleLockGuard,
        runtime: &RuntimeContext,
        read_only: bool,
        caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
    ) -> Result<LifecycleReceipt, ObserverError> {
        let subject = &guard.0;
        let active = subject_active(subject, self)?;
        self.current(subject, &active, runtime)?;
        let done = output_matches(&active, self)?;
        for (index, published) in done.into_iter().enumerate() {
            if published {
                continue;
            }
            if read_only {
                return Err(error(
                    &active.path,
                    "ordinary_finish_publication_prefix_unconfirmed",
                ));
            }
            subject.require_subject(&subject.root, &subject.work_item_id)?;
            let current_active = Active::open(subject)?;
            if current_active.path != active.path
                || legacy_closeout_source::directory_identity(
                    &current_active.path,
                    &current_active.dir,
                )? != self.active
            {
                return Err(error(
                    &active.path,
                    "ordinary_finish_publication_identity_unconfirmed",
                ));
            }
            if !output_matches(&active, self)?[index] {
                if index == 4 {
                    #[cfg(test)]
                    EXIT_BEFORE_SUMMARY.with(|value| {
                        if value.get() {
                            std::process::exit(74);
                        }
                    });
                    self.current(subject, &active, runtime)?;
                    #[cfg(test)]
                    BEFORE_SUMMARY_AUTHORIZATION.with(|hook| {
                        if let Some(hook) = hook.borrow_mut().take() {
                            hook();
                        }
                    });
                    let authority = super::super::task_authorization::require_task_caller(
                        &subject.root,
                        &self.work_item,
                        "finish",
                        runtime,
                        caller,
                    );
                    let admitted = authority.is_ok();
                    authority?;
                    let Some((area, bytes, _)) = read(subject)? else {
                        return Err(error(&active.path, INCOMPATIBLE_PREFIX));
                    };
                    if serde_json::to_vec(self).map_err(|_| {
                        error(&area.path, "ordinary_finish_publication_record_invalid")
                    })? != bytes
                    {
                        return Err(error(
                            &area.path,
                            "ordinary_finish_publication_record_changed",
                        ));
                    }
                    let invalidated = has_invalidation(&area, &bytes, &active, &self.work_item)?;
                    let complete = !invalidated
                        && output_matches(&active, self)?
                            .into_iter()
                            .all(|published| published);
                    match rule::old_finish_write_route!(invalidated, complete, true, admitted) {
                        OldFinishWrite::CommitPendingSummary => {}
                        OldFinishWrite::ReadCommitted => continue,
                        _ => return Err(error(&area.path, INVALIDATED)),
                    }
                }
                let filename = name(&self.work_item, index);
                evidence_store::atomic_replace_cap_strict(
                    &active.dir,
                    &filename,
                    &active.path.join(&filename),
                    self.outputs[index].bytes.as_bytes(),
                )?;
            }
        }
        if !output_matches(&active, self)?
            .iter()
            .all(|complete| *complete)
        {
            return Err(error(
                &active.path,
                "ordinary_finish_publication_readback_failed",
            ));
        }
        Ok(LifecycleReceipt {
            work_item_id: self.work_item.clone(),
            state: "finish_ready".into(),
            timestamp: self.receipt_time.clone(),
            start_advisory: None,
            cleanup_discovery: None,
        })
    }
}

#[cfg(test)]
std::thread_local! {
    pub(crate) static EXIT_BEFORE_SUMMARY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    pub(crate) static BEFORE_PLAN_OBSERVATION: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
        std::cell::RefCell::new(None);
    pub(crate) static BEFORE_SUMMARY_AUTHORIZATION: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
        std::cell::RefCell::new(None);
}

#[cfg(test)]
#[test]
fn finish_status_observes_real_writer_busy_without_wait_or_cross_item_blocking() {
    use std::sync::mpsc;
    use std::time::Duration;
    const SUBJECT: &str = "WI-FINISH-STATUS-BUSY";
    const OTHER: &str = "WI-FINISH-STATUS-INDEPENDENT";
    let fixture = crate::tests::initialized_git_fixture();
    let root = fixture.path().canonicalize().unwrap();
    crate::attach(&root).unwrap();
    let lock_dir = root.join(".ai/locks");
    std::fs::create_dir_all(&lock_dir).unwrap();
    let path = lock_dir.join(format!("{SUBJECT}.lifecycle.lock"));
    assert!(!path.exists());
    let (entered_tx, entered_rx) = mpsc::channel();
    let (locked_tx, locked_rx) = mpsc::channel();
    let (tx, rx) = mpsc::channel();
    let reader = std::thread::spawn(move || {
        let busy = super::observe_committed_status(&root, SUBJECT, |root| {
            entered_tx.send(()).unwrap();
            locked_rx.recv_timeout(Duration::from_secs(3)).unwrap();
            observe_for_status(root, SUBJECT, None)
        });
        let independent = observe_for_status(&root, OTHER, None);
        tx.send((busy, independent)).unwrap();
    });
    entered_rx.recv_timeout(Duration::from_secs(3)).unwrap();
    let writer = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&path)
        .unwrap();
    writer.try_lock().unwrap();
    locked_tx.send(()).unwrap();
    let result = rx.recv_timeout(Duration::from_secs(3));
    drop(writer);
    reader.join().unwrap();
    let (busy, independent) = result.expect("read-only status waited for a held Finish writer");
    assert!(
        matches!(busy, Err(ObserverError::State { message,.. }) if message.contains("verification_publication_busy") && message.contains("do not resend"))
    );
    assert!(matches!(independent, Ok(Observation::Absent)));
    assert_eq!(std::fs::read(&path).unwrap(), b"");
}
