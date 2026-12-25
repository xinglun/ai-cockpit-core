use super::*;

#[path = "selected_lineage_record_rule.rs"]
mod selected_lineage_record_rule;

use selected_lineage_record_rule::{
    RecordRoute, RecordState, RecordTarget, selected_lineage_record_route,
    selected_lineage_record_state,
};

#[path = "successor_projection_member_rule.rs"]
mod successor_projection_member_rule;

use successor_projection_member_rule::successor_projection_member_route;

#[cfg(test)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum RetryWritePoint {
    Prepared,
    Bound,
    Committed,
}

#[cfg(test)]
std::thread_local! {
    pub(super) static EXIT_AT_RETRY_WRITE: std::cell::Cell<Option<RetryWritePoint>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
pub(super) fn retry_write_point(point: RetryWritePoint) {
    if EXIT_AT_RETRY_WRITE.get() == Some(point) {
        std::process::exit(74);
    }
}

#[derive(serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SuccessorMember {
    before: Option<Digest>,
    after: serde_json::Value,
}

#[derive(serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SuccessorIntent {
    schema_version: u32,
    checkout: PathBuf,
    receipt_path: String,
    receipt: serde_json::Value,
    contract: SuccessorMember,
    summary: SuccessorMember,
}

struct SuccessorPublication<'a> {
    root: &'a Path,
    predecessor: &'a str,
    successor: &'a str,
    contract: &'a Contract,
    predecessor_contract_path: &'a Path,
    predecessor_summary_path: &'a Path,
    predecessor_guard: &'a super::super::LifecycleLockGuard,
    successor_guard: &'a super::super::LifecycleLockGuard,
}

pub(super) fn successor_intent_path(
    root: &Path,
    predecessor: &str,
) -> Result<PathBuf, ObserverError> {
    Ok(scaffold_intent_path(root, predecessor)?
        .with_file_name(format!("cockpit-successor-{predecessor}.json")))
}

fn successor_record(path: &Path) -> Result<Option<(Vec<u8>, serde_json::Value)>, ObserverError> {
    let metadata = match path.symlink_metadata() {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(source) => {
            return Err(ObserverError::Read {
                path: path.into(),
                source,
            });
        }
    };
    if !metadata.is_file()
        || metadata.len() > SCAFFOLD_INTENT_LIMIT
        || path.canonicalize().as_deref().ok() != Some(path)
    {
        return Err(recovery_decision_error(
            path,
            "successor_record_identity_unknown",
            "preserve the existing record; unrelated Work Items can continue",
        ));
    }
    let bytes =
        super::super::read_governance_bytes(path).map_err(|source| ObserverError::Read {
            path: path.into(),
            source,
        })?;
    let value = super::super::parse_governance_json(path, &bytes)?;
    Ok(Some((bytes, value)))
}

fn successor_member_state(
    path: &Path,
    member: &SuccessorMember,
    projected: &[u8],
) -> Result<bool, ObserverError> {
    let current = successor_record(path)?;
    let (already_applied, can_publish) = successor_projection_member_route!(
        current.as_ref().map(|(actual, _)| actual.as_slice()),
        projected,
        current
            .as_ref()
            .map(|(actual, _)| Digest::sha256_bytes(actual)),
        member.before
    );
    if already_applied {
        Ok(true)
    } else if can_publish {
        Ok(false)
    } else {
        Err(recovery_decision_error(
            path,
            "successor_projection_conflict",
            "this successor projection no longer matches either transaction image; preserve it",
        ))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg(test)]
pub(super) enum SuccessorWritePoint {
    Prepared,
    Contract,
    Summary,
    Receipt,
}

#[cfg(test)]
std::thread_local! {
    pub(super) static EXIT_AT_SUCCESSOR_WRITE: std::cell::Cell<Option<SuccessorWritePoint>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
fn successor_write_point(point: SuccessorWritePoint) {
    if EXIT_AT_SUCCESSOR_WRITE.get() == Some(point) {
        std::process::exit(75);
    }
}

impl SuccessorPublication<'_> {
    fn require_locks(&self) -> Result<(), ObserverError> {
        self.predecessor_guard
            .require_subject(self.root, self.predecessor)?;
        self.successor_guard
            .require_subject(self.root, self.successor)
    }

    fn validate_predecessor(
        &self,
        typed: &RecoveryDecisionReceipt,
        runtime: &RuntimeContext,
    ) -> Result<(), ObserverError> {
        self.require_locks()?;
        validate_recovery_predecessor_bindings(
            self.root,
            self.predecessor,
            typed,
            Some(runtime),
            self.predecessor_contract_path,
            self.predecessor_summary_path,
            None,
        )
    }

    fn bind(
        &self,
        member: &mut serde_json::Value,
        typed: &RecoveryDecisionReceipt,
        receipt_path: &str,
    ) {
        member["predecessorWorkItemId"] = serde_json::json!(self.predecessor);
        member["predecessorContractDigest"] = serde_json::json!(
            typed
                .current_contract_digest
                .as_ref()
                .unwrap_or(&typed.predecessor_contract_digest)
        );
        member["recoveryDecisionPath"] = serde_json::json!(receipt_path);
    }

    fn bound(
        &self,
        member: &serde_json::Value,
        typed: &RecoveryDecisionReceipt,
        receipt_path: &str,
    ) -> bool {
        member["workItemId"] == self.successor
            && member["repositoryId"] == self.contract.repository_id
            && member["predecessorWorkItemId"] == self.predecessor
            && member["predecessorContractDigest"].as_str()
                == Some(
                    typed
                        .current_contract_digest
                        .as_ref()
                        .unwrap_or(&typed.predecessor_contract_digest)
                        .as_str(),
                )
            && member["recoveryDecisionPath"] == receipt_path
    }

    fn current_projection_complete(
        &self,
        typed: &RecoveryDecisionReceipt,
        receipt_path: &str,
    ) -> Result<bool, ObserverError> {
        for suffix in ["contract.json", "summary.json"] {
            let Some(path) = work_item_artifact_path_optional(self.root, self.successor, suffix)?
            else {
                return Ok(false);
            };
            let Some((_, value)) = successor_record(&path)? else {
                return Ok(false);
            };
            if !self.bound(&value, typed, receipt_path) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn prepare(
        &self,
        typed: &RecoveryDecisionReceipt,
        value: serde_json::Value,
        relative: String,
        contract_path: &Path,
        summary_path: &Path,
    ) -> Result<SuccessorIntent, ObserverError> {
        let (mut contract, mut summary) = if let Some(existing) =
            existing_active_successor_binding(self.root, self.contract, typed)?
        {
            let project = |path: &Path, expected| -> Result<SuccessorMember, ObserverError> {
                let (bytes, after) = successor_record(path)?.ok_or_else(|| {
                    recovery_decision_error(
                        path,
                        "existing_successor_missing",
                        "successor projection disappeared",
                    )
                })?;
                if after != expected {
                    return Err(recovery_decision_error(
                        path,
                        "successor_projection_conflict",
                        "successor changed before binding",
                    ));
                }
                Ok(SuccessorMember {
                    before: Some(Digest::sha256_bytes(&bytes)),
                    after,
                })
            };
            (
                project(&existing.contract_path, existing.contract)?,
                project(&existing.summary_path, existing.summary)?,
            )
        } else {
            let reserved = self
                .root
                .join(".ai/work-items/active")
                .join(format!(".{}.scaffold.reserve", self.successor));
            if reserved.symlink_metadata().is_ok()
                || CommonScaffoldIntent::open(self.root, self.successor)?
                    .read()?
                    .is_some()
                || successor_record(contract_path)?.is_some()
                || successor_record(summary_path)?.is_some()
                || scaffold_intent_path(self.root, self.successor)?
                    .symlink_metadata()
                    .is_ok()
            {
                return Err(recovery_decision_error(
                    contract_path,
                    "successor_projection_conflict",
                    "an existing or partial successor has no matching recovery intent; preserve it",
                ));
            }
            let options = WorkItemStartOptions {
                risk: "unknown".into(),
                authority: "unknown".into(),
                ..Default::default()
            };
            let scaffold = prepare_work_item_scaffold(
                self.root,
                &ContractScaffoldInput {
                    work_item_id: self.successor,
                    mode: self.contract.mode.as_deref().unwrap_or("implementation"),
                    intent: "",
                    goal: "",
                    scope: &[],
                    options: &options,
                    sources: &[],
                    state: ActiveWorkItemSummaryState::NotReady,
                    development_base: None,
                    runtime: None,
                    scope_policy: None,
                },
            )?;
            (
                SuccessorMember {
                    before: None,
                    after: scaffold.contract,
                },
                SuccessorMember {
                    before: None,
                    after: scaffold.summary,
                },
            )
        };
        self.bind(&mut contract.after, typed, &relative);
        self.bind(&mut summary.after, typed, &relative);
        if !self.bound(&contract.after, typed, &relative)
            || !self.bound(&summary.after, typed, &relative)
        {
            return Err(recovery_decision_error(
                summary_path,
                "successor_projection_conflict",
                "the Contract and Summary must both identify the selected successor in this repository",
            ));
        }
        Ok(SuccessorIntent {
            schema_version: 1,
            checkout: self.root.to_owned(),
            receipt_path: relative,
            receipt: value,
            contract,
            summary,
        })
    }

    fn publish(
        &self,
        typed: &RecoveryDecisionReceipt,
        runtime: &RuntimeContext,
    ) -> Result<serde_json::Value, ObserverError> {
        let intent_path = successor_intent_path(self.root, self.predecessor)?;
        let prepared = successor_record(&intent_path)?;
        let value = serde_json::to_value(typed).map_err(|error| {
            recovery_decision_error(&intent_path, "successor_request_invalid", error)
        })?;
        let decisions = self.root.join(".ai/decisions");
        let active = self.root.join(".ai/work-items/active");
        for directory in [&decisions, &active] {
            fs::create_dir_all(directory).map_err(|source| ObserverError::Read {
                path: directory.to_owned(),
                source,
            })?;
            if directory.canonicalize().as_ref().ok() != Some(directory) {
                return Err(recovery_decision_error(
                    directory,
                    "successor_directory_identity_unknown",
                    "recovery directories must not be redirected",
                ));
            }
        }
        if let Ok(Some(existing)) =
            load_recovery_decision(self.root, self.predecessor, Some(runtime))
            && existing.decision == "successor"
            && existing.successor_work_item_id.as_deref() != Some(self.successor)
        {
            return Err(recovery_decision_error(
                &decisions,
                "competing_successor",
                "predecessor already has a different successor",
            ));
        }
        let canonical = decisions.join(format!("{}.recovery.json", self.predecessor));
        let canonical_record = successor_record(&canonical)?;
        let normalize = |candidate: &serde_json::Value| {
            serde_json::from_value::<RecoveryDecisionReceipt>(candidate.clone())
                .and_then(serde_json::to_value)
        };
        if let Some((_, candidate)) = &canonical_record
            && let Ok(older) = serde_json::from_value::<RecoveryDecisionReceipt>(candidate.clone())
            && older.decision == "successor"
            && older.successor_work_item_id.as_deref() != Some(self.successor)
            && self.validate_predecessor(&older, runtime).is_ok()
        {
            return Err(recovery_decision_error(
                &canonical,
                "competing_successor",
                "the predecessor already selected another successor",
            ));
        }
        let digest = cockpit_protocol::digest_json(&value).map_err(|error| {
            recovery_decision_error(&canonical, "successor_request_invalid", error)
        })?;
        let receipt_path = if canonical_record.as_ref().is_none_or(|(_, candidate)| {
            normalize(candidate).is_ok_and(|normalized| normalized == value)
        }) {
            canonical
        } else {
            versioned_recovery_path(&decisions, self.predecessor, &digest)
        };
        let relative = repository_relative_path(self.root, &receipt_path);
        let receipt = successor_record(&receipt_path)?;
        if receipt.as_ref().is_some_and(|(_, candidate)| {
            !normalize(candidate).is_ok_and(|normalized| normalized == value)
        }) {
            return Err(recovery_decision_error(
                &receipt_path,
                "successor_receipt_conflict",
                "a different recovery is already recorded at this path",
            ));
        }
        let intent = prepared
            .as_ref()
            .map(|(_, document)| {
                serde_json::from_value::<SuccessorIntent>(document.clone()).map_err(|error| {
                    recovery_decision_error(&intent_path, "successor_intent_invalid", error)
                })
            })
            .transpose()?;
        if let Some(intent) = &intent
            && (intent.schema_version != 1
                || intent.checkout != self.root
                || intent.receipt_path != relative
                || intent.receipt != value
                || !self.bound(&intent.contract.after, typed, &relative)
                || !self.bound(&intent.summary.after, typed, &relative))
        {
            return Err(recovery_decision_error(
                &intent_path,
                "successor_transaction_pending",
                "resume only the original exact successor decision; independent Work Items can continue",
            ));
        }
        if let Some((_, original)) = &receipt
            && self.current_projection_complete(typed, &relative)?
        {
            validate_recovery_successor_binding(self.root, self.predecessor, typed)?;
            if let Some((bytes, _)) = prepared {
                self.clear_intent(&intent_path, &bytes)?;
            }
            return Ok(original.clone());
        }
        for suffix in ["contract.json", "summary.json", "archive.json"] {
            let path = self.root.join(format!(
                ".ai/work-items/archive/{}.{suffix}",
                self.successor
            ));
            match path.symlink_metadata() {
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(source) => return Err(ObserverError::Read { path, source }),
                Ok(_) => {
                    return Err(recovery_decision_error(
                        path,
                        "successor_projection_conflict",
                        "an archived successor cannot be rebound through active recovery",
                    ));
                }
            }
        }
        let contract_path = active.join(format!("{}.contract.json", self.successor));
        let summary_path = active.join(format!("{}.summary.json", self.successor));
        let (intent_bytes, intent) = match (prepared, intent) {
            (Some((bytes, _)), Some(intent)) => (bytes, intent),
            (None, None) => {
                let intent = self.prepare(
                    typed,
                    value.clone(),
                    relative.clone(),
                    &contract_path,
                    &summary_path,
                )?;
                let bytes = scaffold_record_bytes(&intent_path, &intent)?;
                self.validate_predecessor(typed, runtime)?;
                if super::super::publish_immutable_bytes_no_replace(
                    &intent_path,
                    &bytes,
                    SCAFFOLD_INTENT_LIMIT,
                )? != bytes
                {
                    return Err(recovery_decision_error(
                        &intent_path,
                        "successor_transaction_pending",
                        "different successor request already staged",
                    ));
                }
                (bytes, intent)
            }
            _ => unreachable!("intent and original bytes are paired"),
        };
        #[cfg(test)]
        successor_write_point(SuccessorWritePoint::Prepared);

        let contract_bytes = scaffold_record_bytes(&contract_path, &intent.contract.after)?;
        let summary_bytes = scaffold_record_bytes(&summary_path, &intent.summary.after)?;
        let contract_ready =
            successor_member_state(&contract_path, &intent.contract, &contract_bytes)?;
        let summary_ready = successor_member_state(&summary_path, &intent.summary, &summary_bytes)?;
        self.validate_predecessor(typed, runtime)?;
        self.publish_member(
            &contract_path,
            &intent.contract,
            &contract_bytes,
            contract_ready,
        )?;
        #[cfg(test)]
        successor_write_point(SuccessorWritePoint::Contract);
        self.publish_member(
            &summary_path,
            &intent.summary,
            &summary_bytes,
            summary_ready,
        )?;
        #[cfg(test)]
        successor_write_point(SuccessorWritePoint::Summary);
        self.validate_predecessor(typed, runtime)?;
        if !successor_member_state(&contract_path, &intent.contract, &contract_bytes)?
            || !successor_member_state(&summary_path, &intent.summary, &summary_bytes)?
        {
            return Err(recovery_decision_error(
                &active,
                "successor_projection_incomplete",
                "both successor projections are required before publishing the decision",
            ));
        }
        let expected_receipt = match receipt {
            Some((bytes, _)) => bytes,
            None => scaffold_record_bytes(&receipt_path, &value)?,
        };
        let established = super::super::publish_immutable_bytes_no_replace(
            &receipt_path,
            &expected_receipt,
            SCAFFOLD_INTENT_LIMIT,
        )?;
        if established != expected_receipt {
            return Err(recovery_decision_error(
                &receipt_path,
                "successor_receipt_conflict",
                "recorded receipt changed; it was not overwritten",
            ));
        }
        #[cfg(test)]
        successor_write_point(SuccessorWritePoint::Receipt);
        self.clear_intent(&intent_path, &intent_bytes)?;
        super::super::parse_governance_json(&receipt_path, &established)
    }

    fn publish_member(
        &self,
        path: &Path,
        member: &SuccessorMember,
        bytes: &[u8],
        was_ready: bool,
    ) -> Result<(), ObserverError> {
        self.require_locks()?;
        let ready = successor_member_state(path, member, bytes)?;
        if ready {
            return Ok(());
        }
        if was_ready {
            return Err(recovery_decision_error(
                path,
                "successor_projection_conflict",
                "completed projection reverted during recovery",
            ));
        }
        if member.before.is_some() {
            atomic_write(path, bytes)?;
        } else if super::super::publish_immutable_bytes_no_replace(
            path,
            bytes,
            SCAFFOLD_INTENT_LIMIT,
        )? != bytes
        {
            return Err(recovery_decision_error(
                path,
                "successor_projection_conflict",
                "an unrelated projection appeared; it was not overwritten",
            ));
        }
        Ok(())
    }

    fn clear_intent(&self, path: &Path, bytes: &[u8]) -> Result<(), ObserverError> {
        self.require_locks()?;
        if successor_record(path)?.is_none_or(|(actual, _)| actual != bytes) {
            return Err(recovery_decision_error(
                path,
                "successor_transaction_pending",
                "intent changed; the committed evidence was preserved",
            ));
        }
        fs::remove_file(path).map_err(|source| ObserverError::Read {
            path: path.into(),
            source,
        })
    }
}

pub fn reopen_archived_work_item_with_caller(
    root: &Path,
    work_item_id: &str,
    decision: Option<&serde_json::Value>,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
) -> Result<serde_json::Value, ObserverError> {
    super::super::archived_reopen::reopen_with_current_caller(
        root,
        work_item_id,
        decision,
        runtime,
        caller,
    )
}

pub fn record_recovery_decision(
    root: &Path,
    work_item_id: &str,
    receipt: &serde_json::Value,
    runtime: &RuntimeContext,
) -> Result<serde_json::Value, ObserverError> {
    record_recovery_decision_with_caller(root, work_item_id, receipt, runtime, None)
}

pub fn record_recovery_decision_with_caller(
    root: &Path,
    work_item_id: &str,
    receipt: &serde_json::Value,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
) -> Result<serde_json::Value, ObserverError> {
    validate_work_item_id(work_item_id)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let mut typed: RecoveryDecisionReceipt =
        serde_json::from_value(receipt.clone()).map_err(|error| ObserverError::State {
            path: root.join(".ai/decisions"),
            message: format!("invalid recovery decision receipt: {error}"),
        })?;
    let successor = if matches!(typed.decision.as_str(), "successor" | "supersede") {
        let successor = typed.successor_work_item_id.as_deref().ok_or_else(|| {
            recovery_decision_error(
                &root,
                "successor_identity_invalid",
                "missing successor Work Item",
            )
        })?;
        validate_work_item_id(successor)?;
        if successor.eq_ignore_ascii_case(work_item_id) {
            return Err(recovery_decision_error(
                &root,
                "successor_identity_invalid",
                "successor Work Item equals predecessor",
            ));
        }
        Some(successor.to_owned())
    } else {
        None
    };
    let (lifecycle_guard, successor_guard) = match successor.as_deref() {
        Some(id) if id.to_ascii_lowercase() < work_item_id.to_ascii_lowercase() => {
            let successor_guard = acquire_lifecycle_lock(&root, id)?;
            (
                acquire_lifecycle_lock(&root, work_item_id)?,
                Some(successor_guard),
            )
        }
        Some(id) => {
            let predecessor_guard = acquire_lifecycle_lock(&root, work_item_id)?;
            (predecessor_guard, Some(acquire_lifecycle_lock(&root, id)?))
        }
        None => (acquire_lifecycle_lock(&root, work_item_id)?, None),
    };
    let contract_path = work_item_artifact_path(&root, work_item_id, "contract.json")?;
    let summary_path = work_item_artifact_path(&root, work_item_id, "summary.json")?;
    if let Err(original_error) = validate_recovery_predecessor_bindings(
        &root,
        work_item_id,
        &typed,
        Some(runtime),
        &contract_path,
        &summary_path,
        None,
    ) {
        if typed.decision == "retry"
            && let Some(projected) = project_committed_retry(
                &lifecycle_guard,
                &root,
                work_item_id,
                &contract_path,
                &summary_path,
                &typed,
                (runtime, caller),
            )?
        {
            return Ok(projected);
        }
        return Err(original_error);
    }
    if typed.decision == "successor"
        && typed.successor_binding_mode.as_deref() == Some("existing_active_successor")
    {
        typed.runtime_version = runtime.runtime_version.clone();
        typed.runtime_digest = runtime.runtime_digest.clone();
    }
    require_recovery_decision_authority(&root, work_item_id, &typed, runtime, caller)?;
    if typed.decision == "successor"
        && let (Some(successor_id), Some(successor_guard)) =
            (successor.as_deref(), &successor_guard)
    {
        let contract = read_contract(&contract_path)?;
        return SuccessorPublication {
            root: &root,
            predecessor: work_item_id,
            successor: successor_id,
            contract: &contract,
            predecessor_contract_path: &contract_path,
            predecessor_summary_path: &summary_path,
            predecessor_guard: &lifecycle_guard,
            successor_guard,
        }
        .publish(&typed, runtime);
    }
    if successor_record(&successor_intent_path(&root, work_item_id)?)?.is_some() {
        return Err(recovery_decision_error(
            &root,
            "successor_transaction_pending",
            "resume the exact recorded successor decision before replacing this recovery",
        ));
    }
    if typed.decision == "supersede"
        && validate_recovery_successor_binding(&root, work_item_id, &typed)?
    {
        typed.successor_binding_mode = Some("legacy_terminal_evidence".into());
    }
    let value = serde_json::to_value(&typed).map_err(|error| ObserverError::State {
        path: root.join(".ai/decisions"),
        message: error.to_string(),
    })?;
    let decisions_dir = root.join(".ai/decisions");
    fs::create_dir_all(&decisions_dir).map_err(|source| ObserverError::Read {
        path: decisions_dir.clone(),
        source,
    })?;
    let canonical_path = decisions_dir.join(format!("{work_item_id}.recovery.json"));
    let path = if fs::symlink_metadata(&canonical_path).is_ok() {
        if is_regular_non_symlink(&canonical_path).is_ok_and(|is_file| is_file)
            && read_json(&canonical_path).is_ok_and(|existing| existing == value)
        {
            return Ok(value);
        }
        let digest =
            cockpit_protocol::digest_json(&value).map_err(|error| ObserverError::State {
                path: canonical_path.clone(),
                message: error.to_string(),
            })?;
        versioned_recovery_path(&decisions_dir, work_item_id, &digest)
    } else {
        canonical_path
    };
    if fs::symlink_metadata(&path).is_ok() {
        let existing = read_json(&path)?;
        if existing == value {
            return Ok(existing);
        }
        return Err(ObserverError::State {
            path,
            message: "recovery decision receipt already exists with different content".into(),
        });
    }
    if typed.decision == "retry" {
        publish_retry_decision(
            &lifecycle_guard,
            &root,
            work_item_id,
            &contract_path,
            &summary_path,
            &path,
            &value,
        )?;
        return Ok(value);
    }
    atomic_json(&path, &value)?;
    Ok(value)
}

pub(crate) fn recovery_link_owner_baseline(
    root: &Path,
    successor: &str,
    current: &serde_json::Value,
    summary: &serde_json::Value,
    expected_prior: &Digest,
    pending_request: Option<&RecoveryDecisionReceipt>,
) -> Result<Option<serde_json::Value>, ObserverError> {
    const FIELDS: [&str; 3] = [
        "predecessorWorkItemId",
        "predecessorContractDigest",
        "recoveryDecisionPath",
    ];
    let (Some(predecessor), Some(contract_digest), Some(path)) = (
        current[FIELDS[0]].as_str(),
        current[FIELDS[1]]
            .as_str()
            .and_then(|value| value.parse::<Digest>().ok()),
        current[FIELDS[2]].as_str(),
    ) else {
        return Ok(None);
    };
    if validate_work_item_id(predecessor).is_err() || predecessor.eq_ignore_ascii_case(successor) {
        return Ok(None);
    }
    let committed = FIELDS.iter().all(|key| summary[*key] == current[*key])
        && recovery_path_successor_receipt(root, predecessor, successor, &contract_digest, path)
            .is_some_and(|receipt| {
                receipt.successor_binding_mode.as_deref() == Some("existing_active_successor")
            });
    let pending = if let Some(request) = pending_request
        && request.decision == "successor"
        && request.successor_binding_mode.as_deref() == Some("existing_active_successor")
        && request.predecessor_work_item_id == predecessor
        && request.successor_work_item_id.as_deref() == Some(successor)
        && request.predecessor_contract_digest == contract_digest
    {
        let intent_path = successor_intent_path(root, predecessor)?;
        if let Some((_, value)) = successor_record(&intent_path)? {
            let intent: SuccessorIntent = serde_json::from_value(value).map_err(|error| {
                recovery_decision_error(&intent_path, "successor_intent_invalid", error)
            })?;
            let request_value = serde_json::to_value(request).map_err(|error| {
                recovery_decision_error(&intent_path, "successor_request_invalid", error)
            })?;
            intent.schema_version == 1
                && intent.checkout == root
                && intent.receipt_path == path
                && intent.receipt == request_value
                && intent.contract.before.is_some()
                && intent.contract.after == *current
        } else {
            false
        }
    } else {
        false
    };
    if !committed && !pending {
        return Ok(None);
    }
    for null_fields in 0..(1 << FIELDS.len()) {
        let mut candidate = current.clone();
        let Some(object) = candidate.as_object_mut() else {
            return Ok(None);
        };
        for (index, key) in FIELDS.iter().enumerate() {
            if null_fields & (1 << index) == 0 {
                object.remove(*key);
            } else {
                object.insert((*key).into(), serde_json::Value::Null);
            }
        }
        if cockpit_protocol::digest_json(&candidate).ok().as_ref() == Some(expected_prior) {
            return Ok(Some(candidate));
        }
    }
    Ok(None)
}

pub(super) fn require_recovery_decision_authority(
    root: &Path,
    predecessor: &str,
    receipt: &RecoveryDecisionReceipt,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
) -> Result<(), ObserverError> {
    let action = if receipt.decision == "retry" {
        "run_verification"
    } else {
        cockpit_protocol::RECORD_RECOVERY_DECISION_ACTION
    };
    let contract_path = work_item_artifact_path(root, predecessor, "contract.json")?;
    if receipt.decision != "retry" && contract_path.starts_with(root.join(".ai/work-items/archive"))
    {
        let input = serde_json::to_value(receipt).map_err(|error| {
            recovery_decision_error(&contract_path, "candidate_schema_invalid", error)
        })?;
        super::super::task_authorization::require_exact_archived_recovery(
            root,
            predecessor,
            &cockpit_protocol::ArchivedRecoveryRequest {
                operation: cockpit_protocol::ArchivedRecoveryOperation::RecordSuccessor,
                input,
            },
            runtime,
            caller,
        )?;
    } else {
        super::super::task_authorization::require_task_caller(
            root,
            predecessor,
            action,
            runtime,
            caller,
        )?;
    }
    if let Some(successor) = receipt.successor_work_item_id.as_deref()
        && super::super::task_authorization::task_policy_configured(root, successor)?
    {
        super::super::task_authorization::require_recovery_successor_caller(
            root, successor, runtime, caller, receipt,
        )?;
    }
    Ok(())
}

pub fn record_selected_successor_lineage_recovery(
    root: &Path,
    root_work_item_id: &str,
    receipt: &serde_json::Value,
    runtime: &RuntimeContext,
) -> Result<serde_json::Value, ObserverError> {
    record_selected_successor_lineage_recovery_with_caller(
        root,
        root_work_item_id,
        receipt,
        runtime,
        None,
    )
}

pub fn record_selected_successor_lineage_recovery_with_caller(
    root: &Path,
    root_work_item_id: &str,
    receipt: &serde_json::Value,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
) -> Result<serde_json::Value, ObserverError> {
    validate_work_item_id(root_work_item_id)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let typed: SelectedSuccessorLineageRecoveryReceipt = serde_json::from_value(receipt.clone())
        .map_err(|error| {
            recovery_decision_error(
                root.join(".ai/decisions"),
                "lineage_recovery_schema_invalid",
                format!("invalid selected successor lineage recovery receipt: {error}"),
            )
        })?;
    validate_selected_successor_lineage_recovery(&typed).map_err(|error| {
        recovery_decision_error(
            root.join(".ai/decisions"),
            "lineage_recovery_invalid",
            error.to_string(),
        )
    })?;
    if typed.root_work_item_id != root_work_item_id {
        return Err(recovery_decision_error(
            root.join(".ai/decisions"),
            "lineage_recovery_root_mismatch",
            "selected lineage root does not match the requested Work Item",
        ));
    }
    let _lifecycle_lock = acquire_lifecycle_lock(&root, root_work_item_id)?;
    _lifecycle_lock.require_subject(&root, root_work_item_id)?;
    super::super::task_authorization::require_exact_archived_recovery(
        &root,
        root_work_item_id,
        &cockpit_protocol::ArchivedRecoveryRequest {
            operation: cockpit_protocol::ArchivedRecoveryOperation::RecordSelectedLineage,
            input: receipt.clone(),
        },
        runtime,
        caller,
    )?;
    validate_selected_successor_lineage_binding(&root, &typed, Some(runtime))?;
    let value = serde_json::to_value(&typed).map_err(|error| {
        recovery_decision_error(
            root.join(".ai/decisions"),
            "lineage_recovery_serialize_failed",
            error.to_string(),
        )
    })?;
    let ai_path = root.join(".ai");
    let decisions = ai_path.join("decisions");
    let pinned = crate::legacy_closeout_source::PinnedRoot::open(&root)?;
    let ai = crate::open_cap_directory_nofollow_strict(&pinned.directory()?, ".ai", &ai_path)?;
    let decisions_dir = crate::create_and_open_cap_directory(&ai, "decisions", &decisions)?;
    let decisions_identity =
        crate::legacy_closeout_source::directory_identity(&decisions, &decisions_dir)?;
    let require_current = || {
        _lifecycle_lock.require_subject(&root, root_work_item_id)?;
        pinned.require_current()?;
        let current_ai =
            crate::open_cap_directory_nofollow_strict(&pinned.directory()?, ".ai", &ai_path)?;
        let current =
            crate::open_cap_directory_nofollow_strict(&current_ai, "decisions", &decisions)?;
        if crate::legacy_closeout_source::directory_identity(&decisions, &current)?
            != decisions_identity
        {
            return Err(recovery_decision_error(
                &decisions,
                "lineage_recovery_directory_changed",
                "selected successor lineage recovery directory changed",
            ));
        }
        Ok(())
    };
    let read_record = |name: &str| {
        let path = decisions.join(name);
        match crate::legacy_closeout_source::read_regular_cap_bounded(
            &decisions_dir,
            name,
            &path,
            SCAFFOLD_INTENT_LIMIT,
        ) {
            Ok(bytes) => crate::parse_governance_json(&path, &bytes).map(Some),
            Err(ObserverError::Read { source, .. })
                if source.kind() == std::io::ErrorKind::NotFound =>
            {
                Ok(None)
            }
            Err(error) => Err(error),
        }
    };
    let canonical = format!("{root_work_item_id}.selected-successor-lineage-recovery.json");
    let canonical_record = read_record(&canonical);
    let canonical_state =
        selected_lineage_record_state!(&canonical_record, existing => existing == &value);
    let destination =
        match selected_lineage_record_route!(canonical_state, RecordTarget::CanonicalChoice) {
            RecordRoute::Install => canonical,
            RecordRoute::Replay => {
                require_current()?;
                return Ok(value);
            }
            RecordRoute::Alternate => {
                let digest = cockpit_protocol::digest_json(&value).map_err(|error| {
                    recovery_decision_error(
                        decisions.clone(),
                        "lineage_recovery_digest_invalid",
                        error.to_string(),
                    )
                })?;
                format!(
                    "{root_work_item_id}.selected-successor-lineage-recovery.{}.json",
                    digest.to_string().trim_start_matches("sha256:")
                )
            }
            RecordRoute::Refuse => {
                canonical_record?;
                return Err(recovery_decision_error(
                    decisions.join(&canonical),
                    "lineage_recovery_replay_mismatch",
                    "selected successor lineage recovery canonical record is unusable",
                ));
            }
        };
    let destination_path = decisions.join(&destination);
    let destination_record = read_record(&destination);
    let destination_state =
        selected_lineage_record_state!(&destination_record, existing => existing == &value);
    match selected_lineage_record_route!(destination_state, RecordTarget::SelectedDestination) {
        RecordRoute::Install => {}
        RecordRoute::Replay => {
            require_current()?;
            return Ok(value);
        }
        RecordRoute::Alternate | RecordRoute::Refuse => {
            destination_record?;
            return Err(recovery_decision_error(
                &destination_path,
                "lineage_recovery_replay_mismatch",
                "selected successor lineage recovery receipt already exists with different content",
            ));
        }
    }
    let bytes = serde_json::to_vec_pretty(&value).map_err(|error| {
        recovery_decision_error(
            &destination_path,
            "lineage_recovery_serialize_failed",
            error.to_string(),
        )
    })?;
    if bytes.len() as u64 > SCAFFOLD_INTENT_LIMIT {
        return Err(recovery_decision_error(
            &destination_path,
            "lineage_recovery_size_limit",
            "selected successor lineage recovery receipt exceeds the bounded size limit",
        ));
    }
    crate::evidence_store::write_cap_immutable_checked(
        &decisions_dir,
        &destination,
        &destination_path,
        &bytes,
        require_current,
    )?;
    require_current()?;
    Ok(value)
}
