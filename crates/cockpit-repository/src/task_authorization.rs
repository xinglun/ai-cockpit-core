mod archived_recovery_decision_rule;
mod batch_inspection_rule;
mod batch_manifest_review_rule;
mod batch_outcome_payload_rule;
mod batch_outcome_record_rule;
mod batch_termination_rule;
mod local_owner_batch;

use batch_inspection_rule::batch_inspection_route;
use batch_manifest_review_rule::batch_manifest_review_route;
use batch_outcome_record_rule::{
    BatchOutcomeRecordRoute, batch_attempt_event_matches, batch_outcome_record_route,
};
use batch_termination_rule::batch_termination_route;
pub use local_owner_batch::{
    InitialOwnerBatchPlan, InitialOwnerBatchPlanRequest, InitialOwnerBatchReviewRequest,
    InitialOwnerBatchReviewResult, plan_initial_owner_batch, record_initial_owner_batch,
};

mod single_grant_termination_rule;
use single_grant_termination_rule::single_grant_termination_route;

use super::{
    ObserverError, acquire_lifecycle_lock, create_and_open_cap_directory,
    legacy_closeout_source::{PinnedRoot, read_regular_cap_bounded},
    open_cap_directory_nofollow_strict,
};
use crate::authorization_rules::{
    BatchAuthorityGate, batch_authority_gate, native_task_action_admitted,
};
use crate::evidence_store::write_cap_immutable;
use cap_std::fs::Dir;
use chrono::{DateTime, Utc};
use cockpit_core::Digest;
use cockpit_protocol::{
    AssuranceLevel, Contract, PreflightDecisionEvidence, RuntimeContext, TaskAuthorizationPolicy,
    TaskAuthorizationProjection, TaskAuthorizationTerminationRequest,
};
use serde_json::{Value, json};
use std::fs;
use std::path::{Component, Path, PathBuf};

pub(crate) mod capacity_roster;
mod registered_publication_batch;
use registered_publication_batch::registered_publication_members;

const TASK_AUTHORIZATION_BATCH_DIRECTORY: &str = "task-authorization-batches";
const TASK_AUTHORIZATION_BATCH_MAX_BYTES: u64 = 1024 * 1024;
const TASK_AUTHORIZATION_BATCH_MAX_EVENTS: usize = 4096;

pub fn prepare_task_authorization_batch_manifest(
    root: &Path,
    request: &cockpit_protocol::TaskAuthorizationBatchRequest,
    runtime: &RuntimeContext,
) -> Result<cockpit_protocol::TaskAuthorizationBatchManifest, ObserverError> {
    request.validate().map_err(|e| {
        error(
            root,
            format!("task_authorization_batch_request_invalid: {e}"),
        )
    })?;
    let root = std::fs::canonicalize(root).map_err(|e| error(root, e.to_string()))?;
    let repository_id = super::repository_id(&root).to_string();
    if request.repository_id != repository_id {
        return Err(error(&root, "task_authorization_batch_repository_mismatch"));
    }

    let registered = registered_publication_members(&root, request, runtime)?;
    let capacity = if registered.is_some() {
        capacity_roster::observe_active_capacity(&root)?
    } else {
        None
    };
    let mut members = Vec::with_capacity(request.members.len());
    let mut repository_snapshot = None;
    for requested in &request.members {
        let root = registered_publication_batch::registered_member_root(
            &root,
            registered.as_ref(),
            &requested.work_item_id,
        )?;
        super::validate_work_item_id(&requested.work_item_id)?;
        let relative = own_path(&root, &requested.work_item_id, "contract")?;
        if !relative.starts_with(".ai/work-items/active") {
            return Err(error(
                &root,
                format!(
                    "task_authorization_batch_requires_active_member: {}",
                    requested.work_item_id
                ),
            ));
        }
        let contract_value = native_json(&root, &relative)?;
        if capacity
            .as_ref()
            .is_some_and(|capacity| contract_value["baseRevision"].as_str() != Some(capacity.tip()))
        {
            return Err(error(&root, "capacity_roster_member_not_on_effective_base"));
        }
        if contract_value["repositoryId"] != repository_id
            || contract_value["workItemId"] != requested.work_item_id
        {
            return Err(error(
                &root,
                format!(
                    "task_authorization_batch_member_identity_mismatch: {}",
                    requested.work_item_id
                ),
            ));
        }
        let contract: Contract = serde_json::from_value(contract_value.clone())
            .map_err(|e| error(&root, e.to_string()))?;
        let policy = contract
            .task_authorization_policy()
            .map_err(|e| error(&root, e))?
            .ok_or_else(|| {
                error(
                    &root,
                    format!(
                        "task_authorization_batch_member_has_no_owner_policy: {}",
                        requested.work_item_id
                    ),
                )
            })?;
        if capacity
            .as_ref()
            .is_some_and(|capacity| !capacity.matches_target(policy.public_target.as_ref()))
        {
            return Err(error(&root, "capacity_roster_member_target_mismatch"));
        }
        policy.validate().map_err(|e| error(&root, e))?;
        let projection = assess(&root, &requested.work_item_id, &contract, &policy, runtime)?;
        if projection.state != "active" {
            return Err(error(
                &root,
                format!(
                    "task_authorization_batch_member_not_active: {} ({})",
                    requested.work_item_id, projection.state
                ),
            ));
        }
        let parent_grant_id = projection
            .grant_id
            .ok_or_else(|| error(&root, "task_authorization_batch_parent_grant_missing"))?;
        let scope_digest = projection
            .scope_digest
            .ok_or_else(|| error(&root, "task_authorization_batch_scope_digest_missing"))?;

        let allowed = policy
            .allowed_actions
            .iter()
            .map(String::as_str)
            .collect::<std::collections::BTreeSet<_>>();
        let requested_actions = requested
            .actions
            .iter()
            .map(String::as_str)
            .collect::<std::collections::BTreeSet<_>>();
        if requested.actions.is_empty()
            || requested_actions.len() != requested.actions.len()
            || requested
                .actions
                .iter()
                .any(|action| !allowed.contains(action.as_str()))
        {
            return Err(error(
                &root,
                format!(
                    "task_authorization_batch_actions_exceed_member_policy: {}",
                    requested.work_item_id
                ),
            ));
        }
        let requested_expiry = chrono::DateTime::parse_from_rfc3339(&requested.expires_at)
            .map_err(|e| error(&root, format!("invalid batch member expiry: {e}")))?;
        if let Some(parent_expiry) = policy.expires_at.as_deref() {
            let parent_expiry = chrono::DateTime::parse_from_rfc3339(parent_expiry)
                .map_err(|e| error(&root, format!("invalid parent task expiry: {e}")))?;
            if requested_expiry > parent_expiry {
                return Err(error(
                    &root,
                    format!(
                        "task_authorization_batch_expiry_exceeds_parent: {}",
                        requested.work_item_id
                    ),
                ));
            }
        }
        requested.budget.validate().map_err(|e| error(&root, e))?;
        let declared_checks = contract
            .verification
            .iter()
            .map(|declaration| match declaration {
                cockpit_protocol::VerificationDeclaration::Legacy(command) => command.as_str(),
                cockpit_protocol::VerificationDeclaration::Check(check) => check.check.as_str(),
            })
            .collect::<std::collections::BTreeSet<_>>();
        if requested
            .budget
            .retry_budget_by_check
            .keys()
            .any(|check| !declared_checks.contains(check.as_str()))
        {
            return Err(error(
                &root,
                format!(
                    "task_authorization_batch_retry_check_not_declared: {}",
                    requested.work_item_id
                ),
            ));
        }

        let status =
            super::work_item_status_snapshot_with_runtime(&root, &requested.work_item_id, runtime)?;
        if status.repository_id != repository_id
            || status.source_digests.get("contract")
                != Some(
                    &cockpit_protocol::digest_json(&contract_value)
                        .map_err(|e| error(&root, e.to_string()))?,
                )
        {
            return Err(error(
                &root,
                format!(
                    "task_authorization_batch_member_changed_during_plan: {}",
                    requested.work_item_id
                ),
            ));
        }
        if registered.is_none()
            && repository_snapshot
                .as_ref()
                .is_some_and(|snapshot| snapshot != &status.snapshot_digest)
        {
            return Err(error(
                &root,
                "task_authorization_batch_repository_snapshot_changed_during_plan",
            ));
        }
        repository_snapshot = Some(status.snapshot_digest.clone());

        let current_contract_digest = cockpit_protocol::digest_json(&contract_value)
            .map_err(|e| error(&root, e.to_string()))?;
        if native_json(&root, &relative)? != contract_value {
            return Err(error(
                &root,
                format!(
                    "task_authorization_batch_member_changed_during_plan: {}",
                    requested.work_item_id
                ),
            ));
        }
        members.push(cockpit_protocol::TaskAuthorizationBatchMember {
            work_item_id: requested.work_item_id.clone(),
            contract_digest: current_contract_digest,
            snapshot_digest: status.snapshot_digest,
            scope_digest,
            parent_grant_id,
            actor: policy.agent_actor,
            authority_source: policy.authority_source,
            expires_at: requested.expires_at.clone(),
            actions: requested.actions.clone(),
            public_target: policy.public_target,
            budget: requested.budget.clone(),
        });
    }

    if registered.is_some()
        && registered_publication_members(&root, request, runtime)? != registered
    {
        return Err(error(&root, "registered_publication_batch_member_changed"));
    }
    cockpit_protocol::TaskAuthorizationBatchManifest::new(repository_id, members)
        .map_err(|e| error(&root, e))
}

fn exact_batch_value<T: Eq>(left: &T, right: &T) -> bool {
    left == right
}

fn exact_batch_manifest(
    left: &cockpit_protocol::TaskAuthorizationBatchManifest,
    right: &cockpit_protocol::TaskAuthorizationBatchManifest,
) -> bool {
    use batch_manifest_review_rule::exact_batch_manifest_fields;
    use cockpit_protocol::TaskAuthorizationBatchManifest;
    exact_batch_manifest_fields!(left, right, exact_batch_value)
}

fn exact_batch_review(
    left: &cockpit_protocol::TaskAuthorizationBatchReview,
    right: &cockpit_protocol::TaskAuthorizationBatchReview,
) -> bool {
    use batch_manifest_review_rule::exact_batch_review_fields;
    use cockpit_protocol::TaskAuthorizationBatchReview;
    exact_batch_review_fields!(left, right, exact_batch_value)
}

pub fn record_task_authorization_batch_review(
    root: &Path,
    manifest: &cockpit_protocol::TaskAuthorizationBatchManifest,
    review: &cockpit_protocol::TaskAuthorizationBatchReview,
    runtime: &RuntimeContext,
) -> Result<cockpit_protocol::TaskAuthorizationBatchReceipt, ObserverError> {
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.to_path_buf(),
        source,
    })?;
    manifest.validate().map_err(|source| {
        error(
            &root,
            format!("task_authorization_batch_manifest_invalid: {source}"),
        )
    })?;
    if manifest.repository_id != super::repository_id(&root).to_string() {
        return Err(error(&root, "task_authorization_batch_repository_mismatch"));
    }
    let request = request_from_manifest(manifest);

    let registrations = registered_publication_members(&root, &request, runtime)?;
    let capacity = if registrations.is_some() {
        capacity_roster::observe_active_capacity(&root)?
    } else {
        None
    };
    let mut guards = Vec::with_capacity(manifest.members.len());
    for member in &manifest.members {
        let member_root = registered_publication_batch::registered_member_root(
            &root,
            registrations.as_ref(),
            &member.work_item_id,
        )?;
        let guard = acquire_lifecycle_lock(&member_root, &member.work_item_id)?;
        guard.require_subject(&member_root, &member.work_item_id)?;
        guards.push((member_root, guard));
    }
    let current = prepare_task_authorization_batch_manifest(&root, &request, runtime)?;
    if current != *manifest
        || registered_publication_members(&root, &request, runtime)? != registrations
    {
        return Err(error(
            &root,
            "task_authorization_batch_manifest_stale_before_owner_decision",
        ));
    }
    let candidate = cockpit_protocol::TaskAuthorizationBatchReceipt::new(
        manifest.clone(),
        review.clone(),
        runtime.runtime_version.clone(),
        runtime.runtime_digest.clone(),
        super::now(),
    )
    .map_err(|source| {
        error(
            &root,
            format!("task_authorization_batch_review_invalid: {source}"),
        )
    })?;

    let (pinned, directory, path) = open_task_authorization_batch_directory(&root, true)?;
    let name = batch_receipt_name(&candidate.manifest.manifest_digest)
        .map_err(|source| error(&path, source))?;
    let receipt_path = path.join(&name);
    let existing = read_batch_receipt_file(&root, &directory, &receipt_path, &name)?;
    match batch_manifest_review_route!(
        existing => candidate,
        exact_batch_manifest, exact_batch_review, exact_batch_value
    ) {
        (true, _) => {}
        (false, Some(stored)) => {
            pinned.require_current()?;
            if let Some(capacity) = &capacity {
                capacity.retain_receipt(&root, &stored)?;
            }
            return Ok(stored);
        }
        (false, None) => {
            return Err(error(
                &receipt_path,
                "task_authorization_batch_manifest_already_reviewed_with_different_decision",
            ));
        }
    }
    let bytes = serde_json::to_vec_pretty(&candidate).map_err(|source| {
        error(
            &receipt_path,
            format!("serialize task authorization batch receipt: {source}"),
        )
    })?;
    if bytes.len() as u64 > TASK_AUTHORIZATION_BATCH_MAX_BYTES {
        return Err(error(
            &receipt_path,
            "task_authorization_batch_receipt_too_large",
        ));
    }
    write_cap_immutable(&directory, &name, &receipt_path, &bytes)?;
    pinned.require_current()?;
    let persisted =
        read_batch_receipt_file(&root, &directory, &receipt_path, &name)?.ok_or_else(|| {
            error(
                &receipt_path,
                "task_authorization_batch_receipt_not_persisted",
            )
        })?;
    for ((member_root, guard), member) in guards.iter().zip(&manifest.members) {
        guard.require_subject(member_root, &member.work_item_id)?;
    }
    if persisted != candidate {
        return Err(error(
            &receipt_path,
            "task_authorization_batch_receipt_readback_mismatch",
        ));
    }
    if let Some(capacity) = &capacity {
        capacity.retain_receipt(&root, &persisted)?;
    }
    Ok(persisted)
}

pub fn reserve_task_authorization_batch_start(
    root: &Path,
    request: &cockpit_protocol::TaskAuthorizationBatchStartRequest,
    runtime: &RuntimeContext,
) -> Result<cockpit_protocol::TaskAuthorizationBatchEvent, ObserverError> {
    let (root, receipt, member, guard) = lock_and_load_batch_member(
        root,
        &request.manifest_digest,
        &request.work_item_id,
        runtime,
    )?;
    require_active_batch_member(&root, &member, runtime)?;
    validate_batch_caller(&root, &member, &request.caller)?;
    validate_operation_id(&root, &request.operation_id)?;
    if request.schema_version != cockpit_protocol::TASK_AUTHORIZATION_BATCH_SCHEMA_VERSION
        || !member.actions.contains(&request.action)
    {
        return Err(error(
            &root,
            "task_authorization_batch_start_request_invalid",
        ));
    }
    let events = read_batch_member_events(&root, &receipt, &member, true)?;
    ensure_child_grant_not_terminated(&root, &events)?;
    if let Some(existing) = events.iter().find(|event| {
        event.kind == cockpit_protocol::TaskAuthorizationBatchEventKind::StartReserved
            && event.operation_id == request.operation_id
    }) {
        if existing.action.as_deref() == Some(&request.action) {
            guard.require_subject(&root, &member.work_item_id)?;
            return Ok(existing.clone());
        }
        return Err(error(
            &root,
            "task_authorization_batch_operation_id_conflict",
        ));
    }
    let starts = events
        .iter()
        .filter(|event| {
            event.kind == cockpit_protocol::TaskAuthorizationBatchEventKind::StartReserved
        })
        .count();
    if starts >= member.budget.start_quota as usize {
        return Err(error(
            &root,
            "task_authorization_batch_start_quota_exhausted",
        ));
    }
    let event = new_batch_event(
        &root,
        &receipt,
        &member,
        BatchEventDraft {
            operation_id: request.operation_id.clone(),
            kind: cockpit_protocol::TaskAuthorizationBatchEventKind::StartReserved,
            action: Some(request.action.clone()),
            check_id: None,
            attempt: None,
            outcome: None,
            evidence: None,
            reason: "reserve one start for this exact member operation".into(),
        },
    )?;
    let persisted = append_batch_member_event(&root, &member, event)?;
    guard.require_subject(&root, &member.work_item_id)?;
    Ok(persisted)
}

pub fn reserve_task_authorization_batch_check_attempt(
    root: &Path,
    request: &cockpit_protocol::TaskAuthorizationBatchCheckRequest,
    runtime: &RuntimeContext,
) -> Result<cockpit_protocol::TaskAuthorizationBatchEvent, ObserverError> {
    let (root, receipt, member, guard) = lock_and_load_batch_member(
        root,
        &request.manifest_digest,
        &request.work_item_id,
        runtime,
    )?;
    require_active_batch_member(&root, &member, runtime)?;
    validate_batch_caller(&root, &member, &request.caller)?;
    validate_operation_id(&root, &request.operation_id)?;
    if request.schema_version != cockpit_protocol::TASK_AUTHORIZATION_BATCH_SCHEMA_VERSION
        || !member
            .actions
            .iter()
            .any(|action| action == "run_verification")
        || request.check_id.trim().is_empty()
        || request.check_id.trim() != request.check_id
    {
        return Err(error(
            &root,
            "task_authorization_batch_check_request_invalid",
        ));
    }
    let contract = current_member_contract(&root, &member)?;
    let declared_checks = contract
        .verification
        .iter()
        .map(|declaration| match declaration {
            cockpit_protocol::VerificationDeclaration::Legacy(command) => command.as_str(),
            cockpit_protocol::VerificationDeclaration::Check(check) => check.check.as_str(),
        })
        .collect::<std::collections::BTreeSet<_>>();
    if !declared_checks.contains(request.check_id.as_str()) {
        return Err(error(&root, "task_authorization_batch_check_not_declared"));
    }
    let events = read_batch_member_events(&root, &receipt, &member, true)?;
    ensure_child_grant_not_terminated(&root, &events)?;
    if !events.iter().any(|event| {
        event.kind == cockpit_protocol::TaskAuthorizationBatchEventKind::StartReserved
            && event.operation_id == request.operation_id
    }) {
        return Err(error(&root, "task_authorization_batch_start_required"));
    }
    let reservations = events
        .iter()
        .filter(|event| {
            event.kind == cockpit_protocol::TaskAuthorizationBatchEventKind::CheckAttemptReserved
                && event.operation_id == request.operation_id
                && event.check_id.as_deref() == Some(&request.check_id)
        })
        .collect::<Vec<_>>();
    let next_attempt = (reservations.len() + 1) as u32;
    for (index, reservation) in reservations.iter().enumerate() {
        if reservation.attempt != Some((index + 1) as u32) {
            return Err(error(
                &root,
                "task_authorization_batch_attempt_sequence_invalid",
            ));
        }
    }
    if let Some(previous) = reservations.last() {
        let outcome = latest_check_outcome(
            &events,
            &request.operation_id,
            &request.check_id,
            next_attempt - 1,
        );
        match outcome {
            None => {
                return Err(error(
                    &root,
                    "task_authorization_batch_attempt_outcome_unresolved",
                ));
            }
            Some(cockpit_protocol::TaskAuthorizationBatchAttemptOutcome::Unknown) => {
                return Err(error(
                    &root,
                    "task_authorization_batch_uncertain_outcome_requires_inspection",
                ));
            }
            Some(cockpit_protocol::TaskAuthorizationBatchAttemptOutcome::Passed) => {
                return Err(error(
                    &root,
                    "task_authorization_batch_check_already_passed",
                ));
            }
            Some(
                cockpit_protocol::TaskAuthorizationBatchAttemptOutcome::Failed
                | cockpit_protocol::TaskAuthorizationBatchAttemptOutcome::NotStarted,
            ) => {}
        }
        if previous.attempt.is_none() {
            return Err(error(&root, "task_authorization_batch_attempt_invalid"));
        }
    }
    let additional_attempts = next_attempt.saturating_sub(1) as u8;
    let permitted = member
        .budget
        .retry_budget_by_check
        .get(&request.check_id)
        .copied()
        .unwrap_or_default();
    if additional_attempts > permitted {
        return Err(error(
            &root,
            "task_authorization_batch_retry_budget_exhausted",
        ));
    }
    let event = new_batch_event(
        &root,
        &receipt,
        &member,
        BatchEventDraft {
            operation_id: request.operation_id.clone(),
            kind: cockpit_protocol::TaskAuthorizationBatchEventKind::CheckAttemptReserved,
            action: None,
            check_id: Some(request.check_id.clone()),
            attempt: Some(next_attempt),
            outcome: None,
            evidence: None,
            reason: format!("reserve declared check attempt {next_attempt}"),
        },
    )?;
    let persisted = append_batch_member_event(&root, &member, event)?;
    guard.require_subject(&root, &member.work_item_id)?;
    Ok(persisted)
}

pub fn record_task_authorization_batch_check_outcome(
    root: &Path,
    request: &cockpit_protocol::TaskAuthorizationBatchOutcomeRequest,
    runtime: &RuntimeContext,
) -> Result<cockpit_protocol::TaskAuthorizationBatchEvent, ObserverError> {
    let (root, receipt, member, guard) = lock_and_load_batch_member(
        root,
        &request.manifest_digest,
        &request.work_item_id,
        runtime,
    )?;
    validate_batch_caller(&root, &member, &request.caller)?;
    validate_operation_id(&root, &request.operation_id)?;
    validate_batch_evidence(&root, &request.evidence_ref, &request.reason)?;
    if request.schema_version != cockpit_protocol::TASK_AUTHORIZATION_BATCH_SCHEMA_VERSION
        || request.attempt == 0
        || request.check_id.trim().is_empty()
        || request.check_id.trim() != request.check_id
        || request.outcome == cockpit_protocol::TaskAuthorizationBatchAttemptOutcome::NotStarted
    {
        return Err(error(
            &root,
            "task_authorization_batch_outcome_request_invalid",
        ));
    }
    let events = read_batch_member_events(&root, &receipt, &member, true)?;
    let route = batch_outcome_record_route!(
        ensure_reserved_check_attempt(
            &root,
            &events,
            &request.operation_id,
            &request.check_id,
            request.attempt,
        ),
        find_check_result(
            &events,
            &request.operation_id,
            &request.check_id,
            request.attempt,
        ),
        existing => batch_outcome_payload_rule::exact_batch_outcome_payload!(
            existing.kind => cockpit_protocol::TaskAuthorizationBatchEventKind::CheckOutcomeRecorded,
            existing.outcome => Some(request.outcome),
            existing.evidence_ref.as_deref() => Some(request.evidence_ref.as_str()),
            existing.evidence_digest.as_ref() => Some(&request.evidence_digest),
            existing.reason.as_str() => request.reason.as_str(), PartialEq::eq
        )
    )?;
    match route {
        BatchOutcomeRecordRoute::Replay(existing) => return Ok(existing.clone()),
        BatchOutcomeRecordRoute::Conflict => {
            return Err(error(
                &root,
                "task_authorization_batch_attempt_result_conflict",
            ));
        }
        BatchOutcomeRecordRoute::Append => {}
    }
    let event = new_batch_event(
        &root,
        &receipt,
        &member,
        BatchEventDraft {
            operation_id: request.operation_id.clone(),
            kind: cockpit_protocol::TaskAuthorizationBatchEventKind::CheckOutcomeRecorded,
            action: None,
            check_id: Some(request.check_id.clone()),
            attempt: Some(request.attempt),
            outcome: Some(request.outcome),
            evidence: Some((
                request.evidence_ref.clone(),
                request.evidence_digest.clone(),
            )),
            reason: request.reason.clone(),
        },
    )?;
    let persisted = append_batch_member_event(&root, &member, event)?;
    guard.require_subject(&root, &member.work_item_id)?;
    Ok(persisted)
}

pub fn inspect_task_authorization_batch_check_outcome(
    root: &Path,
    request: &cockpit_protocol::TaskAuthorizationBatchInspectionRequest,
    runtime: &RuntimeContext,
) -> Result<cockpit_protocol::TaskAuthorizationBatchEvent, ObserverError> {
    let (root, receipt, member, guard) = lock_and_load_batch_member(
        root,
        &request.manifest_digest,
        &request.work_item_id,
        runtime,
    )?;
    validate_batch_caller(&root, &member, &request.caller)?;
    validate_operation_id(&root, &request.operation_id)?;
    validate_batch_evidence(&root, &request.evidence_ref, &request.reason)?;
    if request.schema_version != cockpit_protocol::TASK_AUTHORIZATION_BATCH_SCHEMA_VERSION
        || request.attempt == 0
        || request.check_id.trim().is_empty()
        || request.check_id.trim() != request.check_id
        || request.inspected_outcome
            == cockpit_protocol::TaskAuthorizationBatchAttemptOutcome::Unknown
    {
        return Err(error(
            &root,
            "task_authorization_batch_inspection_request_invalid",
        ));
    }
    let events = read_batch_member_events(&root, &receipt, &member, true)?;
    let reserved = ensure_reserved_check_attempt(
        &root,
        &events,
        &request.operation_id,
        &request.check_id,
        request.attempt,
    );
    let route = batch_inspection_route!(reserved, find_check_result(
        &events, &request.operation_id, &request.check_id, request.attempt,
    ),
        existing => batch_outcome_payload_rule::exact_batch_outcome_payload!(
            existing.kind => cockpit_protocol::TaskAuthorizationBatchEventKind::CheckOutcomeInspected,
            existing.outcome => Some(request.inspected_outcome),
            existing.evidence_ref.as_deref() => Some(request.evidence_ref.as_str()),
            existing.evidence_digest.as_ref() => Some(&request.evidence_digest),
            existing.reason.as_str() => request.reason.as_str(), PartialEq::eq
        ),
        existing => existing.kind == cockpit_protocol::TaskAuthorizationBatchEventKind::CheckOutcomeRecorded
            && existing.outcome == Some(cockpit_protocol::TaskAuthorizationBatchAttemptOutcome::Unknown)
    )?;
    match route {
        (true, _) => {}
        (false, Some(existing)) => return Ok(existing.clone()),
        (false, None) => {
            return Err(error(
                &root,
                "task_authorization_batch_attempt_is_not_uncertain",
            ));
        }
    }
    let event = new_batch_event(
        &root,
        &receipt,
        &member,
        BatchEventDraft {
            operation_id: request.operation_id.clone(),
            kind: cockpit_protocol::TaskAuthorizationBatchEventKind::CheckOutcomeInspected,
            action: None,
            check_id: Some(request.check_id.clone()),
            attempt: Some(request.attempt),
            outcome: Some(request.inspected_outcome),
            evidence: Some((
                request.evidence_ref.clone(),
                request.evidence_digest.clone(),
            )),
            reason: request.reason.clone(),
        },
    )?;
    let persisted = append_batch_member_event(&root, &member, event)?;
    guard.require_subject(&root, &member.work_item_id)?;
    Ok(persisted)
}

pub fn terminate_task_authorization_batch_member(
    root: &Path,
    request: &cockpit_protocol::TaskAuthorizationBatchTerminationRequest,
    runtime: &RuntimeContext,
) -> Result<cockpit_protocol::TaskAuthorizationBatchEvent, ObserverError> {
    let (root, receipt, member, guard) = lock_and_load_batch_member(
        root,
        &request.manifest_digest,
        &request.work_item_id,
        runtime,
    )?;
    validate_batch_caller(&root, &member, &request.caller)?;
    validate_batch_evidence(&root, "native-task-authorization-batch", &request.reason)?;
    if request.schema_version != cockpit_protocol::TASK_AUTHORIZATION_BATCH_SCHEMA_VERSION {
        return Err(error(
            &root,
            "task_authorization_batch_termination_request_invalid",
        ));
    }
    let events = read_batch_member_events(&root, &receipt, &member, true)?;
    let decision = format!("{:?}", request.decision).to_lowercase();
    let prior = events
        .iter()
        .find(|event| event.kind == cockpit_protocol::TaskAuthorizationBatchEventKind::Terminated);
    match batch_termination_route!(prior, existing =>
        existing.action.as_deref() => Some(decision.as_str()), existing.reason.as_str() => request.reason.as_str()
    ) {
        (true, _) => {}
        (false, Some(existing)) => return Ok(existing.clone()),
        (false, None) => {
            return Err(error(
                &root,
                "task_authorization_batch_termination_conflict",
            ));
        }
    }
    let operation_id = format!("terminate-{}", member.work_item_id);
    let event = new_batch_event(
        &root,
        &receipt,
        &member,
        BatchEventDraft {
            operation_id,
            kind: cockpit_protocol::TaskAuthorizationBatchEventKind::Terminated,
            action: Some(decision),
            check_id: None,
            attempt: None,
            outcome: None,
            evidence: None,
            reason: request.reason.clone(),
        },
    )?;
    let persisted = append_batch_member_event(&root, &member, event)?;
    guard.require_subject(&root, &member.work_item_id)?;
    Ok(persisted)
}

pub fn inspect_task_authorization_batch_member(
    root: &Path,
    manifest_digest: &cockpit_core::Digest,
    work_item_id: &str,
    runtime: &RuntimeContext,
) -> Result<cockpit_protocol::TaskAuthorizationBatchMemberLedger, ObserverError> {
    super::lifecycle_lock_guard::read_committed_without_repair(root, work_item_id, |root| {
        inspect_locked_batch_member(root, manifest_digest, work_item_id, runtime)
    })
}

fn inspect_locked_batch_member(
    root: &Path,
    manifest_digest: &Digest,
    work_item_id: &str,
    runtime: &RuntimeContext,
) -> Result<cockpit_protocol::TaskAuthorizationBatchMemberLedger, ObserverError> {
    let (receipt, member) = load_batch_member(root, manifest_digest, work_item_id)?;
    let events = read_batch_member_events(root, &receipt, &member, false)?;
    let starts_used = events
        .iter()
        .filter(|event| {
            event.kind == cockpit_protocol::TaskAuthorizationBatchEventKind::StartReserved
        })
        .count() as u32;
    let now = Utc::now();
    let expiry = DateTime::parse_from_rfc3339(&member.expires_at)
        .map_err(|source| error(root, format!("invalid batch member expiry: {source}")))?;
    let parent_state = current_member_authorization_state(root, &member, runtime)?;
    let terminal_state = events
        .iter()
        .find(|event| event.kind == cockpit_protocol::TaskAuthorizationBatchEventKind::Terminated)
        .and_then(|event| event.action.as_deref());
    let (authorization_state, next_action) = if expiry <= now {
        ("expired", "do_not_start")
    } else if let Some(state) = terminal_state {
        (state, "do_not_start")
    } else if parent_state != "active" {
        (parent_state.as_str(), "do_not_start")
    } else {
        ("active", "continue_exact_member")
    };
    let mut blockers = Vec::new();
    if authorization_state != "active" {
        blockers.push(format!(
            "task_authorization_batch_member_{authorization_state}"
        ));
    }
    if starts_used >= member.budget.start_quota {
        blockers.push("task_authorization_batch_start_quota_exhausted".into());
    }
    if has_unresolved_attempt(&events) {
        blockers.push("task_authorization_batch_attempt_outcome_unresolved".into());
    }
    Ok(cockpit_protocol::TaskAuthorizationBatchMemberLedger {
        schema_version: cockpit_protocol::TASK_AUTHORIZATION_BATCH_SCHEMA_VERSION,
        repository_id: receipt.repository_id,
        work_item_id: member.work_item_id.clone(),
        manifest_digest: receipt.manifest.manifest_digest,
        grant_id: receipt
            .child_grants
            .iter()
            .find(|grant| grant.work_item_id == member.work_item_id)
            .expect("receipt validates every manifest grant")
            .grant_id
            .clone(),
        authorization_state: authorization_state.into(),
        starts_used,
        start_quota: member.budget.start_quota,
        events,
        blockers,
        next_action: next_action.into(),
    })
}

fn lock_and_load_batch_member(
    root: &Path,
    manifest_digest: &cockpit_core::Digest,
    work_item_id: &str,
    _runtime: &RuntimeContext,
) -> Result<
    (
        PathBuf,
        cockpit_protocol::TaskAuthorizationBatchReceipt,
        cockpit_protocol::TaskAuthorizationBatchMember,
        super::LifecycleLockGuard,
    ),
    ObserverError,
> {
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    super::validate_work_item_id(work_item_id)?;
    let guard = acquire_lifecycle_lock(&root, work_item_id)?;
    let (receipt, member) = load_batch_member(&root, manifest_digest, work_item_id)?;
    guard.require_subject(&root, work_item_id)?;
    Ok((root, receipt, member, guard))
}

fn load_batch_member(
    root: &Path,
    manifest_digest: &Digest,
    work_item_id: &str,
) -> Result<
    (
        cockpit_protocol::TaskAuthorizationBatchReceipt,
        cockpit_protocol::TaskAuthorizationBatchMember,
    ),
    ObserverError,
> {
    let receipt = read_task_authorization_batch_receipt(root, manifest_digest)?;
    let member = receipt
        .manifest
        .members
        .iter()
        .find(|member| member.work_item_id == work_item_id)
        .cloned()
        .ok_or_else(|| error(root, "task_authorization_batch_member_not_selected"))?;
    let grant = receipt
        .child_grants
        .iter()
        .find(|grant| grant.work_item_id == work_item_id)
        .ok_or_else(|| error(root, "task_authorization_batch_child_grant_missing"))?;
    if grant.member != member || grant.manifest_digest != *manifest_digest {
        return Err(error(root, "task_authorization_batch_child_grant_mismatch"));
    }
    Ok((receipt, member))
}

pub(crate) fn read_task_authorization_batch_receipt(
    root: &Path,
    digest: &cockpit_core::Digest,
) -> Result<cockpit_protocol::TaskAuthorizationBatchReceipt, ObserverError> {
    let (pinned, directory, path) = open_task_authorization_batch_directory(root, false)?;
    let name = batch_receipt_name(digest).map_err(|source| error(&path, source))?;
    let receipt_path = path.join(&name);
    let receipt = read_batch_receipt_file(root, &directory, &receipt_path, &name)?
        .ok_or_else(|| error(&receipt_path, "task_authorization_batch_receipt_missing"))?;
    if receipt.manifest.manifest_digest != *digest {
        return Err(error(
            &receipt_path,
            "task_authorization_batch_digest_mismatch",
        ));
    }
    pinned.require_current()?;
    Ok(receipt)
}

fn current_member_contract(
    root: &Path,
    member: &cockpit_protocol::TaskAuthorizationBatchMember,
) -> Result<Contract, ObserverError> {
    let relative = own_path(root, &member.work_item_id, "contract")?;
    if !relative.starts_with(".ai/work-items/active") {
        return Err(error(root, "task_authorization_batch_member_not_active"));
    }
    let value = native_json(root, &relative)?;
    let digest =
        cockpit_protocol::digest_json(&value).map_err(|source| error(root, source.to_string()))?;
    if digest != member.contract_digest
        || value["repositoryId"] != super::repository_id(root).to_string()
        || value["workItemId"] != member.work_item_id
    {
        return Err(error(
            root,
            "task_authorization_batch_contract_binding_changed",
        ));
    }
    serde_json::from_value(value).map_err(|source| error(root, source.to_string()))
}

fn current_member_authorization_state(
    root: &Path,
    member: &cockpit_protocol::TaskAuthorizationBatchMember,
    runtime: &RuntimeContext,
) -> Result<String, ObserverError> {
    let relative = own_path(root, &member.work_item_id, "contract")?;
    if !relative.starts_with(".ai/work-items/active") {
        return Ok("archived".into());
    }
    let value = native_json(root, &relative)?;
    let digest =
        cockpit_protocol::digest_json(&value).map_err(|source| error(root, source.to_string()))?;
    if digest != member.contract_digest
        || value["repositoryId"] != super::repository_id(root).to_string()
        || value["workItemId"] != member.work_item_id
    {
        return Ok("contract_changed".into());
    }
    let contract: Contract =
        serde_json::from_value(value).map_err(|source| error(root, source.to_string()))?;
    let policy = contract
        .task_authorization_policy()
        .map_err(|source| error(root, source))?
        .ok_or_else(|| error(root, "task_authorization_batch_parent_policy_missing"))?;
    let projection = assess(root, &member.work_item_id, &contract, &policy, runtime)?;
    use crate::authorization_rules::{batch_expiry_reached, batch_parent_expiry_reached};
    let gate = batch_authority_gate!(
        projection => member,
        policy,
        |state: &str| state == "active",
        {
            let expiry = DateTime::parse_from_rfc3339(&member.expires_at)
                .map_err(|source| error(root, format!("invalid batch member expiry: {source}")))?;
            batch_expiry_reached!(expiry, Utc::now())
        },
        batch_parent_expiry_reached!(
            policy.expires_at.as_deref(),
            parent_expiry => batch_expiry_reached!(
                DateTime::parse_from_rfc3339(parent_expiry)
                    .map_err(|source| error(root, format!("invalid parent grant expiry: {source}")))?,
                Utc::now()
            )
        )
    );
    Ok(match gate {
        BatchAuthorityGate::BindingChanged => "parent_grant_changed".into(),
        BatchAuthorityGate::ParentInactive => format!("parent_{}", projection.state),
        BatchAuthorityGate::Expired => "expired".into(),
        BatchAuthorityGate::ParentExpired => "parent_expired".into(),
        BatchAuthorityGate::Active => "active".into(),
    })
}

fn require_active_batch_member(
    root: &Path,
    member: &cockpit_protocol::TaskAuthorizationBatchMember,
    runtime: &RuntimeContext,
) -> Result<(), ObserverError> {
    let state = current_member_authorization_state(root, member, runtime)?;
    if state == "active" {
        Ok(())
    } else {
        Err(error(
            root,
            format!("task_authorization_batch_member_{state}"),
        ))
    }
}

fn validate_batch_caller(
    root: &Path,
    member: &cockpit_protocol::TaskAuthorizationBatchMember,
    caller: &cockpit_protocol::TaskAuthorizationCaller,
) -> Result<(), ObserverError> {
    if caller.schema_version != 1
        || caller.actor != member.actor
        || caller.authority_source != member.authority_source
        || caller.assurance != cockpit_protocol::AssuranceLevel::SelfDeclared
    {
        return Err(error(root, "task_authorization_batch_caller_mismatch"));
    }
    Ok(())
}

fn validate_operation_id(root: &Path, operation_id: &str) -> Result<(), ObserverError> {
    if operation_id.trim().is_empty()
        || operation_id.trim() != operation_id
        || operation_id.len() > 512
        || operation_id.chars().any(char::is_control)
    {
        return Err(error(root, "task_authorization_batch_operation_id_invalid"));
    }
    Ok(())
}

fn validate_batch_evidence(
    root: &Path,
    evidence_ref: &str,
    reason: &str,
) -> Result<(), ObserverError> {
    if evidence_ref.trim().is_empty()
        || evidence_ref.trim() != evidence_ref
        || evidence_ref.len() > 4096
        || reason.trim().is_empty()
        || reason.len() > 16 * 1024
    {
        return Err(error(root, "task_authorization_batch_evidence_invalid"));
    }
    Ok(())
}

struct BatchEventDraft {
    operation_id: String,
    kind: cockpit_protocol::TaskAuthorizationBatchEventKind,
    action: Option<String>,
    check_id: Option<String>,
    attempt: Option<u32>,
    outcome: Option<cockpit_protocol::TaskAuthorizationBatchAttemptOutcome>,
    evidence: Option<(String, cockpit_core::Digest)>,
    reason: String,
}

fn new_batch_event(
    root: &Path,
    receipt: &cockpit_protocol::TaskAuthorizationBatchReceipt,
    member: &cockpit_protocol::TaskAuthorizationBatchMember,
    draft: BatchEventDraft,
) -> Result<cockpit_protocol::TaskAuthorizationBatchEvent, ObserverError> {
    let grant_id = receipt
        .child_grants
        .iter()
        .find(|grant| grant.work_item_id == member.work_item_id)
        .ok_or_else(|| error(root, "task_authorization_batch_child_grant_missing"))?
        .grant_id
        .clone();
    let mut event = cockpit_protocol::TaskAuthorizationBatchEvent {
        schema_version: cockpit_protocol::TASK_AUTHORIZATION_BATCH_SCHEMA_VERSION,
        repository_id: receipt.repository_id.clone(),
        work_item_id: member.work_item_id.clone(),
        manifest_digest: receipt.manifest.manifest_digest.clone(),
        grant_id,
        sequence: 0,
        operation_id: draft.operation_id,
        kind: draft.kind,
        action: draft.action,
        check_id: draft.check_id,
        attempt: draft.attempt,
        outcome: draft.outcome,
        evidence_ref: draft
            .evidence
            .as_ref()
            .map(|(reference, _)| reference.clone()),
        evidence_digest: draft.evidence.map(|(_, digest)| digest),
        reason: draft.reason,
        recorded_at: super::now(),
        record_digest: cockpit_core::Digest::sha256_bytes(b""),
    };
    event.record_digest = event
        .computed_digest()
        .map_err(|source| error(root, source))?;
    Ok(event)
}

fn open_batch_member_event_directory(
    root: &Path,
    manifest_digest: &cockpit_core::Digest,
    work_item_id: &str,
    create: bool,
) -> Result<(PinnedRoot, Dir, PathBuf), ObserverError> {
    let (pinned, mut directory, mut path) = open_task_authorization_batch_directory(root, create)?;
    let digest_name = batch_receipt_name(manifest_digest)
        .map_err(|source| error(&path, source))?
        .trim_end_matches(".json")
        .to_owned();
    directory = open_batch_child_directory(&directory, &path, &digest_name, create)?;
    path.push(&digest_name);
    directory = open_batch_child_directory(&directory, &path, "members", create)?;
    path.push("members");
    directory = open_batch_child_directory(&directory, &path, work_item_id, create)?;
    path.push(work_item_id);
    directory = open_batch_child_directory(&directory, &path, "events", create)?;
    path.push("events");
    pinned.require_current()?;
    Ok((pinned, directory, path))
}

fn open_batch_child_directory(
    parent: &Dir,
    parent_path: &Path,
    name: &str,
    create: bool,
) -> Result<Dir, ObserverError> {
    let path = parent_path.join(name);
    if create {
        create_and_open_cap_directory(parent, name, &path)
    } else {
        open_cap_directory_nofollow_strict(parent, name, &path)
    }
}

fn read_batch_member_events(
    root: &Path,
    receipt: &cockpit_protocol::TaskAuthorizationBatchReceipt,
    member: &cockpit_protocol::TaskAuthorizationBatchMember,
    create: bool,
) -> Result<Vec<cockpit_protocol::TaskAuthorizationBatchEvent>, ObserverError> {
    let (_, _, batch_path) = open_task_authorization_batch_directory(root, false)?;
    let event_path = batch_path
        .join(
            batch_receipt_name(&receipt.manifest.manifest_digest)
                .map_err(|source| error(&batch_path, source))?
                .trim_end_matches(".json"),
        )
        .join("members")
        .join(&member.work_item_id)
        .join("events");
    if !create {
        match fs::symlink_metadata(&event_path) {
            Err(source) if source.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(source) => {
                return Err(ObserverError::Read {
                    path: event_path,
                    source,
                });
            }
            Ok(metadata) if !metadata.is_dir() || metadata.file_type().is_symlink() => {
                return Err(error(
                    &event_path,
                    "task_authorization_batch_event_directory_invalid",
                ));
            }
            Ok(_) => {}
        }
    }
    let (pinned, directory, path) = open_batch_member_event_directory(
        root,
        &receipt.manifest.manifest_digest,
        &member.work_item_id,
        create,
    )?;
    let entries = directory.entries().map_err(|source| ObserverError::Read {
        path: path.clone(),
        source,
    })?;
    let mut names = Vec::new();
    for (index, entry) in entries.enumerate() {
        if index >= TASK_AUTHORIZATION_BATCH_MAX_EVENTS {
            return Err(error(
                &path,
                "task_authorization_batch_event_budget_exceeded",
            ));
        }
        let entry = entry.map_err(|source| ObserverError::Read {
            path: path.clone(),
            source,
        })?;
        let name = entry.file_name();
        let name = name
            .to_str()
            .ok_or_else(|| error(&path, "task_authorization_batch_event_filename_invalid"))?;
        if !name.ends_with(".json") {
            return Err(error(
                &path,
                "task_authorization_batch_event_filename_invalid",
            ));
        }
        names.push(name.to_owned());
    }
    names.sort();
    let mut events = Vec::with_capacity(names.len());
    for name in names {
        let bytes = read_regular_cap_bounded(
            &directory,
            &name,
            &path.join(&name),
            TASK_AUTHORIZATION_BATCH_MAX_BYTES,
        )?;
        super::reject_duplicate_json_keys(&bytes).map_err(|source| {
            error(
                &path,
                format!("task_authorization_batch_event_invalid: {source}"),
            )
        })?;
        let event: cockpit_protocol::TaskAuthorizationBatchEvent = serde_json::from_slice(&bytes)
            .map_err(|source| {
            error(
                &path,
                format!("task_authorization_batch_event_invalid: {source}"),
            )
        })?;
        event
            .validate_integrity()
            .map_err(|source| error(&path, source))?;
        let expected = batch_event_name(event.sequence, &event.record_digest)
            .map_err(|source| error(&path, source))?;
        if name != expected
            || event.repository_id != receipt.repository_id
            || event.work_item_id != member.work_item_id
            || event.manifest_digest != receipt.manifest.manifest_digest
            || event.grant_id
                != receipt
                    .child_grants
                    .iter()
                    .find(|grant| grant.work_item_id == member.work_item_id)
                    .ok_or_else(|| error(&path, "task_authorization_batch_child_grant_missing"))?
                    .grant_id
            || event.sequence != (events.len() + 1) as u64
        {
            return Err(error(&path, "task_authorization_batch_event_chain_invalid"));
        }
        events.push(event);
    }
    pinned.require_current()?;
    Ok(events)
}

fn append_batch_member_event(
    root: &Path,
    member: &cockpit_protocol::TaskAuthorizationBatchMember,
    mut event: cockpit_protocol::TaskAuthorizationBatchEvent,
) -> Result<cockpit_protocol::TaskAuthorizationBatchEvent, ObserverError> {
    let receipt = read_task_authorization_batch_receipt(root, &event.manifest_digest)?;
    let events = read_batch_member_events(root, &receipt, member, true)?;
    if events.len() >= TASK_AUTHORIZATION_BATCH_MAX_EVENTS {
        return Err(error(
            root,
            "task_authorization_batch_event_budget_exceeded",
        ));
    }
    event.sequence = (events.len() + 1) as u64;
    event.record_digest = event
        .computed_digest()
        .map_err(|source| error(root, source))?;
    let (pinned, directory, path) =
        open_batch_member_event_directory(root, &event.manifest_digest, &event.work_item_id, true)?;
    let name = batch_event_name(event.sequence, &event.record_digest)
        .map_err(|source| error(&path, source))?;
    let bytes = serde_json::to_vec_pretty(&event)
        .map_err(|source| error(&path, format!("serialize batch event: {source}")))?;
    write_cap_immutable(&directory, &name, &path.join(&name), &bytes)?;
    pinned.require_current()?;
    let refreshed = read_batch_member_events(root, &receipt, member, false)?;
    if refreshed.last() != Some(&event) {
        return Err(error(
            &path,
            "task_authorization_batch_event_readback_mismatch",
        ));
    }
    Ok(event)
}

fn batch_event_name(sequence: u64, digest: &cockpit_core::Digest) -> Result<String, String> {
    let digest = digest
        .as_str()
        .strip_prefix("sha256:")
        .ok_or_else(|| "task authorization batch event digest prefix is invalid".to_owned())?;
    if digest.len() != 64 || !digest.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("task authorization batch event digest is invalid".into());
    }
    Ok(format!("{sequence:08}-{digest}.json"))
}

fn find_check_result<'a>(
    events: &'a [cockpit_protocol::TaskAuthorizationBatchEvent],
    operation_id: &str,
    check_id: &str,
    attempt: u32,
) -> Option<&'a cockpit_protocol::TaskAuthorizationBatchEvent> {
    events.iter().rev().find(|event| {
        batch_attempt_event_matches!(
            event.kind, cockpit_protocol::TaskAuthorizationBatchEventKind::CheckOutcomeRecorded
                | cockpit_protocol::TaskAuthorizationBatchEventKind::CheckOutcomeInspected,
            event.operation_id.as_str() => operation_id,
            event.check_id.as_deref() => check_id, event.attempt => attempt, PartialEq::eq
        )
    })
}

fn latest_check_outcome(
    events: &[cockpit_protocol::TaskAuthorizationBatchEvent],
    operation_id: &str,
    check_id: &str,
    attempt: u32,
) -> Option<cockpit_protocol::TaskAuthorizationBatchAttemptOutcome> {
    find_check_result(events, operation_id, check_id, attempt).and_then(|event| event.outcome)
}

fn ensure_reserved_check_attempt(
    root: &Path,
    events: &[cockpit_protocol::TaskAuthorizationBatchEvent],
    operation_id: &str,
    check_id: &str,
    attempt: u32,
) -> Result<(), ObserverError> {
    if events.iter().any(|event| {
        batch_attempt_event_matches!(
            event.kind, cockpit_protocol::TaskAuthorizationBatchEventKind::CheckAttemptReserved,
            event.operation_id.as_str() => operation_id,
            event.check_id.as_deref() => check_id, event.attempt => attempt, PartialEq::eq
        )
    }) {
        Ok(())
    } else {
        Err(error(root, "task_authorization_batch_attempt_not_reserved"))
    }
}

fn ensure_child_grant_not_terminated(
    root: &Path,
    events: &[cockpit_protocol::TaskAuthorizationBatchEvent],
) -> Result<(), ObserverError> {
    if events
        .iter()
        .any(|event| event.kind == cockpit_protocol::TaskAuthorizationBatchEventKind::Terminated)
    {
        Err(error(root, "task_authorization_batch_member_terminated"))
    } else {
        Ok(())
    }
}

fn has_unresolved_attempt(events: &[cockpit_protocol::TaskAuthorizationBatchEvent]) -> bool {
    events
        .iter()
        .filter(|event| {
            event.kind == cockpit_protocol::TaskAuthorizationBatchEventKind::CheckAttemptReserved
        })
        .any(|reservation| {
            reservation
                .check_id
                .as_deref()
                .zip(reservation.attempt)
                .is_none_or(|(check, attempt)| {
                    matches!(
                        latest_check_outcome(events, &reservation.operation_id, check, attempt),
                        None | Some(
                            cockpit_protocol::TaskAuthorizationBatchAttemptOutcome::Unknown
                        )
                    )
                })
        })
}

fn request_from_manifest(
    manifest: &cockpit_protocol::TaskAuthorizationBatchManifest,
) -> cockpit_protocol::TaskAuthorizationBatchRequest {
    cockpit_protocol::TaskAuthorizationBatchRequest {
        schema_version: cockpit_protocol::TASK_AUTHORIZATION_BATCH_SCHEMA_VERSION,
        repository_id: manifest.repository_id.clone(),
        members: manifest
            .members
            .iter()
            .map(
                |member| cockpit_protocol::TaskAuthorizationBatchMemberRequest {
                    work_item_id: member.work_item_id.clone(),
                    actions: member.actions.clone(),
                    expires_at: member.expires_at.clone(),
                    budget: member.budget.clone(),
                },
            )
            .collect(),
    }
}

fn batch_receipt_name(digest: &cockpit_core::Digest) -> Result<String, String> {
    let value = digest
        .as_str()
        .strip_prefix("sha256:")
        .ok_or_else(|| "task authorization batch digest prefix is invalid".to_owned())?;
    if value.len() != 64 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("task authorization batch digest is invalid".into());
    }
    Ok(format!("{value}.json"))
}

fn open_task_authorization_batch_directory(
    root: &Path,
    create: bool,
) -> Result<(PinnedRoot, Dir, PathBuf), ObserverError> {
    let pinned = PinnedRoot::open(root)?;
    let root_directory = pinned.directory()?;
    let ai_path = root.join(".ai");
    let ai = open_cap_directory_nofollow_strict(&root_directory, ".ai", &ai_path)?;
    let evidence_path = ai_path.join("evidence");
    let evidence = open_cap_directory_nofollow_strict(&ai, "evidence", &evidence_path)?;
    let directory_path = evidence_path.join(TASK_AUTHORIZATION_BATCH_DIRECTORY);
    let directory = if create {
        create_and_open_cap_directory(
            &evidence,
            TASK_AUTHORIZATION_BATCH_DIRECTORY,
            &directory_path,
        )?
    } else {
        open_cap_directory_nofollow_strict(
            &evidence,
            TASK_AUTHORIZATION_BATCH_DIRECTORY,
            &directory_path,
        )?
    };
    pinned.require_current()?;
    Ok((pinned, directory, directory_path))
}

fn read_batch_receipt_file(
    root: &Path,
    directory: &Dir,
    path: &Path,
    name: &str,
) -> Result<Option<cockpit_protocol::TaskAuthorizationBatchReceipt>, ObserverError> {
    let bytes =
        match read_regular_cap_bounded(directory, name, path, TASK_AUTHORIZATION_BATCH_MAX_BYTES) {
            Ok(bytes) => bytes,
            Err(ObserverError::Read { source, .. })
                if source.kind() == std::io::ErrorKind::NotFound =>
            {
                return Ok(None);
            }
            Err(error) => return Err(error),
        };
    super::reject_duplicate_json_keys(&bytes).map_err(|source| {
        error(
            path,
            format!("task_authorization_batch_duplicate_key: {source}"),
        )
    })?;
    let receipt: cockpit_protocol::TaskAuthorizationBatchReceipt = serde_json::from_slice(&bytes)
        .map_err(|source| {
        error(
            path,
            format!("task_authorization_batch_receipt_invalid: {source}"),
        )
    })?;
    receipt
        .validate_integrity()
        .map_err(|source| error(path, source))?;
    if receipt.repository_id != super::repository_id(root).to_string()
        || batch_receipt_name(&receipt.manifest.manifest_digest)
            .map_err(|source| error(path, source))?
            != name
    {
        return Err(error(
            path,
            "task_authorization_batch_receipt_identity_mismatch",
        ));
    }
    Ok(Some(receipt))
}

fn error(path: &Path, message: impl Into<String>) -> ObserverError {
    ObserverError::State {
        path: path.into(),
        message: message.into(),
    }
}

fn own_path(root: &Path, wi: &str, suffix: &str) -> Result<PathBuf, ObserverError> {
    let active = PathBuf::from(format!(".ai/work-items/active/{wi}.{suffix}.json"));
    match std::fs::symlink_metadata(root.join(&active)) {
        Ok(_) => Ok(active),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(PathBuf::from(format!(
            ".ai/work-items/archive/{wi}.{suffix}.json"
        ))),
        Err(e) => Err(error(root, e.to_string())),
    }
}

fn native_json(root: &Path, relative: &Path) -> Result<Value, ObserverError> {
    let bytes = native_record_bytes(root, relative)?;
    let path = root.join(relative);
    super::reject_duplicate_json_keys(&bytes).map_err(|e| error(&path, e))?;
    serde_json::from_slice(&bytes).map_err(|e| error(&path, e.to_string()))
}

pub(super) fn native_record_bytes(root: &Path, relative: &Path) -> Result<Vec<u8>, ObserverError> {
    let pinned = PinnedRoot::open(root)?;
    let mut directory = pinned.directory()?;
    let mut path = root.to_path_buf();
    let names: Vec<_> = relative
        .components()
        .map(|component| match component {
            Component::Normal(name) => Ok(name.to_owned()),
            _ => Err(error(relative, "invalid task authority native path")),
        })
        .collect::<Result<_, _>>()?;
    let (name, parents) = names
        .split_last()
        .ok_or_else(|| error(relative, "missing native filename"))?;
    let mut identities = Vec::new();
    for parent in parents {
        path.push(parent);
        directory = super::open_cap_directory_nofollow_strict(
            &directory,
            &parent.to_string_lossy(),
            &path,
        )?;
        identities.push(super::legacy_closeout_source::directory_identity(
            &path, &directory,
        )?);
    }
    let file_path = path.join(name);
    let bytes = super::legacy_closeout_source::read_regular_cap_bounded(
        &directory,
        &name.to_string_lossy(),
        &file_path,
        8 * 1024 * 1024,
    )?;
    pinned.require_current()?;
    let mut current = pinned.directory()?;
    path = root.into();
    for (parent, identity) in parents.iter().zip(identities) {
        path.push(parent);
        current =
            super::open_cap_directory_nofollow_strict(&current, &parent.to_string_lossy(), &path)?;
        if super::legacy_closeout_source::directory_identity(&path, &current)? != identity {
            return Err(error(&path, "task authority parent identity changed"));
        }
    }
    Ok(bytes)
}

fn projection(
    policy: &TaskAuthorizationPolicy,
    state: &str,
    reason: &str,
) -> TaskAuthorizationProjection {
    TaskAuthorizationProjection {
        state: state.into(),
        assurance: AssuranceLevel::SelfDeclared,
        agent_actor: policy.agent_actor.clone(),
        authority_source: policy.authority_source.clone(),
        grant_id: None,
        scope_digest: None,
        expires_at: policy.expires_at.clone(),
        reason: reason.into(),
    }
}

fn assess(
    root: &Path,
    wi: &str,
    contract: &Contract,
    policy: &TaskAuthorizationPolicy,
    runtime: &RuntimeContext,
) -> Result<TaskAuthorizationProjection, ObserverError> {
    assess_bound_grant(root, wi, contract, policy, runtime, true, None)
}

fn assess_bound_grant(
    root: &Path,
    wi: &str,
    contract: &Contract,
    policy: &TaskAuthorizationPolicy,
    runtime: &RuntimeContext,
    project_closed_work_item: bool,
    pending_recovery: Option<&cockpit_protocol::RecoveryDecisionReceipt>,
) -> Result<TaskAuthorizationProjection, ObserverError> {
    assess_bound_grant_and_owner(
        root,
        wi,
        contract,
        policy,
        runtime,
        project_closed_work_item,
        pending_recovery,
    )
    .map(|(projection, _)| projection)
}

#[derive(Eq, PartialEq)]
pub(super) struct ArchivedReopenOwner {
    pub(super) actor: String,
    pub(super) receipt_digest: Digest,
}

fn assess_bound_grant_and_owner(
    root: &Path,
    wi: &str,
    contract: &Contract,
    policy: &TaskAuthorizationPolicy,
    runtime: &RuntimeContext,
    project_closed_work_item: bool,
    pending_recovery: Option<&cockpit_protocol::RecoveryDecisionReceipt>,
) -> Result<(TaskAuthorizationProjection, Option<ArchivedReopenOwner>), ObserverError> {
    let contract_path = own_path(root, wi, "contract")?;
    let current = native_json(root, &contract_path)?;
    let current_digest =
        cockpit_protocol::digest_json(&current).map_err(|e| error(root, e.to_string()))?;
    if current["repositoryId"] != super::repository_id(root).to_string()
        || current["workItemId"] != wi
    {
        return Err(error(
            root,
            "task authorization repository or Work Item mismatch",
        ));
    }
    let summary = native_json(root, &own_path(root, wi, "summary")?)?;
    let history = super::read_work_item_contract_amendments(root, wi)?;
    let mut value = summary.get("decisionEvidence").cloned();
    let expected_prior = history
        .last()
        .map(|tail| tail.new_contract_digest.clone())
        .or_else(|| {
            summary["decisionEvidence"]["contractDigest"]
                .as_str()?
                .parse()
                .ok()
        });
    let mechanically_linked = if let Some(prior) = expected_prior.as_ref()
        && prior != &current_digest
    {
        super::lifecycle::recovery_link_owner_baseline(
            root,
            wi,
            &current,
            &summary,
            prior,
            pending_recovery,
        )?
    } else {
        None
    };
    let (governed_contract, governed_digest) = match (mechanically_linked, expected_prior) {
        (Some(before), Some(digest)) => (before, digest),
        _ => (current.clone(), current_digest),
    };
    let mut baseline = governed_contract.clone();
    if value
        .as_ref()
        .is_none_or(|owner| owner["contractDigest"] != json!(governed_digest))
    {
        if let Some((owner_contract, owner)) =
            super::contract_amendment::reviewed_task_owner_baseline(
                root,
                wi,
                &governed_digest,
                runtime,
                &governed_contract,
            )?
        {
            let typed: Contract = serde_json::from_value(owner_contract.clone())
                .map_err(|e| error(root, e.to_string()))?;
            if typed
                .task_authorization_policy()
                .map_err(|e| error(root, e))?
                .as_ref()
                != Some(policy)
            {
                return Err(error(
                    root,
                    "task policy differs from the native owner baseline",
                ));
            }
            baseline = owner_contract;
            value = Some(owner);
        } else {
            return Ok((
                projection(
                    policy,
                    "owner_review_required",
                    "The current task policy needs its exact native owner decision or validated mechanical lineage.",
                ),
                None,
            ));
        }
    }
    let value = value.ok_or_else(|| error(root, "native task owner input missing"))?;
    let (owner, owner_digest) = validate_owner_decision(root, wi, contract, &baseline, &value)?;
    let canonical = PathBuf::from(format!(".ai/decisions/{wi}.preflight-review.json"));
    let stored = native_json(root, &canonical)?;
    if stored != value {
        let indexed = PathBuf::from(format!(
            ".ai/decisions/{wi}.preflight-review.{}.json",
            owner_digest.to_string().trim_start_matches("sha256:")
        ));
        if native_json(root, &indexed)? != value {
            return Err(error(root, "native task owner receipt does not match"));
        }
    }
    super::contract_amendment::validate_transition_chain(
        root,
        wi,
        &history,
        Some(&governed_digest),
    )?;
    let mut result = owner_bound_task_projection(root, wi, contract, policy, &baseline, &owner)?;
    let deadline = policy
        .expires_at
        .as_deref()
        .map(DateTime::parse_from_rfc3339)
        .transpose()
        .map_err(|e| error(root, format!("invalid task authorization deadline: {e}")))?;
    if contract_path.starts_with(".ai/work-items/archive") {
        result.state = "delivery_only".into();
        result.reason = "Archived source is immutable; only the declared remaining delivery and resource lifecycle may continue.".into();
    }
    let terminal = read_termination(root, wi, &result, policy)?;
    let deadline_first = deadline.is_some_and(|deadline| {
        deadline_reached(deadline, authorization_deadline_observed_at())
            && terminal.as_ref().is_none_or(|v| {
                DateTime::parse_from_rfc3339(v["recordedAt"].as_str().unwrap_or_default())
                    .is_ok_and(|at| deadline <= at)
            })
    });
    if deadline_first {
        result.state = "expired".into();
        result.reason = "The declared task authorization deadline has been reached.".into();
    } else if let Some(record) = terminal {
        result.state = record["request"]["decision"]
            .as_str()
            .unwrap_or_default()
            .into();
        result.reason =
            "An immutable bound termination ended this grant without changing business completion."
                .into();
    } else if project_closed_work_item
        && contract_path.starts_with(".ai/work-items/archive")
        && super::close_decision_is_valid_for_status(root, wi, &contract.repository_id)
    {
        result.state = "closeout_only".into();
        result.reason = "The task is closed. Only explicitly preauthorized native closeout publication and auxiliary cleanup may continue; source work cannot reopen.".into();
    }
    Ok((
        result,
        Some(ArchivedReopenOwner {
            actor: owner.recorded_by,
            receipt_digest: owner_digest,
        }),
    ))
}

fn validate_owner_decision(
    root: &Path,
    wi: &str,
    contract: &Contract,
    baseline: &Value,
    value: &Value,
) -> Result<(PreflightDecisionEvidence, Digest), ObserverError> {
    let baseline_digest =
        cockpit_protocol::digest_json(baseline).map_err(|e| error(root, e.to_string()))?;
    let owner: PreflightDecisionEvidence = serde_json::from_value(value.clone())
        .map_err(|e| error(root, format!("invalid task owner review: {e}")))?;
    if owner.schema_version != 1
        || owner.decision_id != "contract-preflight-review"
        || owner.decision != "confirm_review"
        || owner.work_item_id != wi
        || owner.repository_id != contract.repository_id
        || owner.contract_digest != baseline_digest
        || owner.recorded_by.trim().is_empty()
        || owner.reason.trim().is_empty()
        || DateTime::parse_from_rfc3339(&owner.recorded_at).is_err()
    {
        return Err(error(
            root,
            "task owner review is foreign, stale or malformed",
        ));
    }
    let owner_digest =
        cockpit_protocol::digest_json(value).map_err(|e| error(root, e.to_string()))?;
    Ok((owner, owner_digest))
}

fn owner_bound_task_projection(
    root: &Path,
    wi: &str,
    contract: &Contract,
    policy: &TaskAuthorizationPolicy,
    baseline: &Value,
    owner: &PreflightDecisionEvidence,
) -> Result<TaskAuthorizationProjection, ObserverError> {
    let scope = json!({
        "repositoryId":baseline["repositoryId"], "workItemId":wi, "goal":baseline["goal"],
        "scope":baseline["scope"], "outOfScope":baseline["outOfScope"],
        "verification":baseline["verification"], "acceptanceCriteria":baseline["acceptanceCriteria"],
    });
    let scope_digest =
        cockpit_protocol::digest_json(&scope).map_err(|e| error(root, e.to_string()))?;
    let mut result = projection(
        policy,
        "active",
        "The native owner-reviewed task boundary remains current; verification freshness is independent.",
    );
    result.grant_id = Some(
        cockpit_protocol::digest_json(&json!({
            "schemaVersion":1, "repositoryId":contract.repository_id, "workItemId":wi,
        "ownerContractDigest":owner.contract_digest, "policy":policy, "scopeDigest":scope_digest,
        }))
        .map_err(|e| error(root, e.to_string()))?,
    );
    result.scope_digest = Some(scope_digest);
    Ok(result)
}

#[path = "task_authorization/historical_archive.rs"]
mod historical_archive;

pub(crate) use historical_archive::{
    HistoricalArchiveAuthorityFacts, validate_historical_archive_authority,
};

fn terminal_path(wi: &str, task: &TaskAuthorizationProjection) -> Result<PathBuf, ObserverError> {
    let grant = task
        .grant_id
        .as_ref()
        .ok_or_else(|| error(Path::new(wi), "task grant is not owner-bound"))?;
    Ok(PathBuf::from(format!(
        ".ai/decisions/{wi}.task-authorization.{}.terminated.json",
        grant.as_str().trim_start_matches("sha256:")
    )))
}

fn check_terminal_request(
    root: &Path,
    policy: &TaskAuthorizationPolicy,
    task: &TaskAuthorizationProjection,
    request: &TaskAuthorizationTerminationRequest,
) -> Result<(), ObserverError> {
    if request.schema_version != 1
        || Some(&request.grant_id) != task.grant_id.as_ref()
        || request.caller.schema_version != 1
        || request.caller.actor != policy.agent_actor
        || request.caller.authority_source != policy.authority_source
        || request.caller.assurance != AssuranceLevel::SelfDeclared
        || request.reason.trim().is_empty()
        || request.reason.len() > 16 * 1024
    {
        return Err(error(
            root,
            "task termination caller, grant or input mismatch",
        ));
    }
    Ok(())
}

fn read_termination(
    root: &Path,
    wi: &str,
    task: &TaskAuthorizationProjection,
    policy: &TaskAuthorizationPolicy,
) -> Result<Option<Value>, ObserverError> {
    let relative = terminal_path(wi, task)?;
    match std::fs::symlink_metadata(root.join(&relative)) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(error(root, e.to_string())),
        Ok(_) => {}
    }
    let value = native_json(root, &relative)?;
    validate_bound_termination(
        root,
        &super::repository_id(root).to_string(),
        wi,
        task,
        policy,
        value,
    )
    .map(Some)
}

fn validate_bound_termination(
    root: &Path,
    repository_id: &str,
    wi: &str,
    task: &TaskAuthorizationProjection,
    policy: &TaskAuthorizationPolicy,
    mut value: Value,
) -> Result<Value, ObserverError> {
    let fields = [
        "schemaVersion",
        "repositoryId",
        "workItemId",
        "grantId",
        "scopeDigest",
        "request",
        "recordedAt",
        "runtimeVersion",
        "runtimeDigest",
        "recordDigest",
    ];
    if value.as_object().is_none_or(|object| {
        object.len() != fields.len() || object.keys().any(|key| !fields.contains(&key.as_str()))
    }) || value["runtimeVersion"]
        .as_str()
        .is_none_or(|version| version.trim().is_empty())
        || value["runtimeDigest"]
            .as_str()
            .is_none_or(|digest| !cockpit_core::Digest::is_valid(digest))
    {
        return Err(error(root, "invalid task termination record schema"));
    }
    let digest = value
        .as_object_mut()
        .and_then(|v| v.remove("recordDigest"))
        .ok_or_else(|| error(root, "task termination digest missing"))?;
    let actual = cockpit_protocol::digest_json(&value).map_err(|e| error(root, e.to_string()))?;
    let request: TaskAuthorizationTerminationRequest =
        serde_json::from_value(value["request"].clone()).map_err(|e| error(root, e.to_string()))?;
    check_terminal_request(root, policy, task, &request)?;
    if value["schemaVersion"] != 1
        || value["repositoryId"] != repository_id
        || value["workItemId"] != wi
        || value["grantId"] != json!(task.grant_id)
        || value["scopeDigest"] != json!(task.scope_digest)
        || digest != json!(actual)
        || DateTime::parse_from_rfc3339(value["recordedAt"].as_str().unwrap_or_default()).is_err()
    {
        return Err(error(
            root,
            "task termination native binding or digest mismatch",
        ));
    }
    value["recordDigest"] = digest;
    Ok(value)
}

pub(crate) fn record_termination_unlocked(
    root: &Path,
    wi: &str,
    value: &Value,
    runtime: &RuntimeContext,
) -> Result<Value, ObserverError> {
    let request: TaskAuthorizationTerminationRequest = serde_json::from_value(value.clone())
        .map_err(|e| error(root, format!("invalid task termination input: {e}")))?;
    let contract_value = native_json(root, &own_path(root, wi, "contract")?)?;
    let contract: Contract =
        serde_json::from_value(contract_value).map_err(|e| error(root, e.to_string()))?;
    let policy = contract
        .task_authorization_policy()
        .map_err(|e| error(root, e))?
        .ok_or_else(|| error(root, "task termination has no explicit owner policy"))?;
    let task = assess(root, wi, &contract, &policy, runtime)?;
    let route = single_grant_termination_route!(
        check_terminal_request(root, &policy, &task, &request),
        read_termination(root, wi, &task, &policy),
        existing => existing["request"] == *value
    )?;
    match route {
        (true, _) => {}
        (false, Some(existing)) => return Ok(existing),
        (false, None) => {
            return Err(error(
                root,
                "task termination is immutable and conflicts with this request",
            ));
        }
    }
    let relative = terminal_path(wi, &task)?;
    let mut record = json!({
        "schemaVersion":1, "repositoryId":contract.repository_id, "workItemId":wi,
        "grantId":task.grant_id, "scopeDigest":task.scope_digest, "request":request,
        "recordedAt":Utc::now().to_rfc3339(), "runtimeVersion":runtime.runtime_version,
        "runtimeDigest":runtime.runtime_digest,
    });
    record["recordDigest"] =
        json!(cockpit_protocol::digest_json(&record).map_err(|e| error(root, e.to_string()))?);
    let pinned = PinnedRoot::open(root)?;
    let directory = pinned.directory()?;
    let ai_path = root.join(".ai");
    let ai = super::open_cap_directory_nofollow_strict(&directory, ".ai", &ai_path)?;
    let decisions_path = ai_path.join("decisions");
    let decisions = super::open_cap_directory_nofollow_strict(&ai, "decisions", &decisions_path)?;
    let identities = [
        super::legacy_closeout_source::directory_identity(&ai_path, &ai)?,
        super::legacy_closeout_source::directory_identity(&decisions_path, &decisions)?,
    ];
    let check_parent = || -> Result<(), ObserverError> {
        pinned.require_current()?;
        let current_root = pinned.directory()?;
        let current_ai = super::open_cap_directory_nofollow_strict(&current_root, ".ai", &ai_path)?;
        let current_decisions =
            super::open_cap_directory_nofollow_strict(&current_ai, "decisions", &decisions_path)?;
        if identities
            != [
                super::legacy_closeout_source::directory_identity(&ai_path, &current_ai)?,
                super::legacy_closeout_source::directory_identity(
                    &decisions_path,
                    &current_decisions,
                )?,
            ]
        {
            return Err(error(root, "task termination parent identity changed"));
        }
        Ok(())
    };
    check_parent()?;
    let bytes = serde_json::to_vec_pretty(&record).map_err(|e| error(root, e.to_string()))?;
    super::evidence_store::write_cap_immutable(
        &decisions,
        relative
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| error(root, "invalid termination filename"))?,
        &root.join(&relative),
        &bytes,
    )?;
    check_parent()?;
    let stored = read_termination(root, wi, &task, &policy)?;
    if stored.as_ref() != Some(&record) {
        return Err(error(root, "task termination publication is incomplete"));
    }
    Ok(record)
}

#[derive(Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ArchivePublicationAuthority {
    pub(crate) grant_id: Digest,
    pub(crate) owner_receipt_digest: Digest,
    pub(crate) scope_digest: Digest,
}

pub(crate) enum ArchiveAuthorityBoundary {
    OriginalPublication,
    CommittedJournalSettlement,
}

pub(crate) fn archive_publication_authority(
    root: &Path,
    wi: &str,
    contract: &Contract,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
    boundary: ArchiveAuthorityBoundary,
) -> Result<Option<ArchivePublicationAuthority>, ObserverError> {
    let Some(policy) = contract
        .task_authorization_policy()
        .map_err(|error_text| error(root, error_text))?
    else {
        return Ok(None);
    };
    let caller = caller.ok_or_else(|| error(root, "archive_settlement_caller_required"))?;
    if caller.schema_version != 1
        || caller.actor != policy.agent_actor
        || caller.authority_source != policy.authority_source
        || caller.assurance != AssuranceLevel::SelfDeclared
    {
        return Err(error(root, "task_authorization_caller_mismatch"));
    }
    let (current, owner) =
        assess_bound_grant_and_owner(root, wi, contract, &policy, runtime, true, None)?;
    let expected_state = match boundary {
        ArchiveAuthorityBoundary::OriginalPublication => "active",
        ArchiveAuthorityBoundary::CommittedJournalSettlement => "delivery_only",
    };
    if current.state != expected_state {
        return Err(error(root, format!("task_authorization_{}", current.state)));
    }
    if !policy
        .allowed_actions
        .iter()
        .any(|action| action == "archive_when_reviewed")
    {
        return Err(error(
            root,
            "archive_settlement_not_covered_by_original_policy",
        ));
    }
    let unavailable = || error(root, "archive_settlement_owner_binding_unavailable");
    Ok(Some(ArchivePublicationAuthority {
        grant_id: current.grant_id.ok_or_else(unavailable)?,
        owner_receipt_digest: owner.ok_or_else(unavailable)?.receipt_digest,
        scope_digest: current.scope_digest.ok_or_else(unavailable)?,
    }))
}

pub(crate) fn task_authorization_projection(
    root: &Path,
    wi: &str,
    contract: &Contract,
    runtime: &RuntimeContext,
) -> Result<Option<TaskAuthorizationProjection>, ObserverError> {
    let Some(policy) = contract
        .task_authorization_policy()
        .map_err(|e| error(root, e))?
    else {
        return Ok(None);
    };
    Ok(Some(
        assess(root, wi, contract, &policy, runtime)
            .unwrap_or_else(|e| projection(&policy, "invalid", &e.to_string())),
    ))
}

pub fn assess_task_authorization(
    root: &Path,
    wi: &str,
    request: &cockpit_protocol::TaskAuthorizationRequest,
    runtime: &RuntimeContext,
) -> Result<cockpit_protocol::TaskAuthorizationAssessment, ObserverError> {
    super::validate_work_item_id(wi)?;
    let status = super::work_item_status_snapshot_with_runtime(root, wi, runtime)?;
    let checked = if request.schema_version != 1 {
        Err(error(root, "task_authorization_request_schema_invalid"))
    } else {
        require_task_caller(root, wi, &request.action, runtime, Some(&request.caller))
            .and_then(|()| check_request_intent(root, wi, request))
    };
    let authorized = checked.is_ok() && status.task_authorization.is_some();
    let action_class =
        cockpit_protocol::task_authorization_action(&request.action).map(|entry| entry.class);
    let runtime_action =
        action_class == Some(cockpit_protocol::TaskAuthorizationActionClass::RuntimeAdmission);
    let native_operation =
        action_class == Some(cockpit_protocol::TaskAuthorizationActionClass::NativeOperation);
    let admitted = runtime_action.then(|| status.safe_actions.contains(&request.action));
    let (next, reason) = match checked {
        Err(e) => ("stop", e.to_string()),
        Ok(()) if !authorized => ("owner_review_required", "No explicit owner-bound task authorization is configured.".into()),
        Ok(()) if admitted == Some(false) => ("resolve_current_gate", "The task authority remains valid, but current Runtime admission rejects this operation. Follow its current safeActions; do not request the same task authorization again.".into()),
        Ok(()) if request.action == "run_verification" && status.evidence_freshness.state != "fresh" => ("reverify", "Authority remains valid. Execute current verification because evidence is missing or stale; source changes alone do not require new owner approval.".into()),
        Ok(()) if native_operation => ("check_operation_boundary", "Task authority permits this intent. The supported caller-bearing native operation checks its exact input and lifecycle phase under its own lock; generic safeActions does not project that input-specific admission. No prior query authorizes the effect.".into()),
        Ok(()) if admitted.is_none() => ("check_host_boundary", "The task boundary permits this intent. Host/provider permission and the actual operation's fresh checks remain independent.".into()),
        Ok(()) => ("continue", "The explicit task authority and current Runtime action admission both permit continuation.".into()),
    };
    Ok(cockpit_protocol::TaskAuthorizationAssessment {
        authority: status.task_authorization,
        requested_action: request.action.clone(),
        authorized,
        action_admitted: admitted,
        evidence_freshness: status.evidence_freshness,
        next_action: next.into(),
        reason,
    })
}

pub(crate) fn check_request_intent(
    root: &Path,
    wi: &str,
    request: &cockpit_protocol::TaskAuthorizationRequest,
) -> Result<(), ObserverError> {
    let root = std::fs::canonicalize(root).map_err(|e| error(root, e.to_string()))?;
    let relative = own_path(&root, wi, "contract")?;
    let contract: Contract = serde_json::from_value(native_json(&root, &relative)?)
        .map_err(|e| error(&root, e.to_string()))?;
    let policy = contract
        .task_authorization_policy()
        .map_err(|e| error(&root, e))?
        .ok_or_else(|| error(&root, "task_authorization_not_configured"))?;
    let Some(action) = cockpit_protocol::task_authorization_action(&request.action) else {
        return Err(error(&root, "task_authorization_intent_outside_scope"));
    };
    if (matches!(
        request.action.as_str(),
        "modify_source" | cockpit_protocol::FREEZE_LOCAL_CANDIDATE_ACTION
    ) && request.paths.is_empty())
        || ((request.public_target.is_some() || action.requires_public_destination())
            && request.public_target != policy.public_target)
    {
        return Err(error(&root, "task_authorization_intent_outside_scope"));
    }
    check_task_paths(&root, &contract, &request.paths)
}

fn check_task_paths(
    root: &Path,
    contract: &Contract,
    paths: &[String],
) -> Result<(), ObserverError> {
    for path in paths {
        if path.is_empty()
            || path.contains('\\')
            || path.contains(':')
            || path
                .split('/')
                .any(|part| part.is_empty() || part == "." || part == "..")
            || super::scope_pattern_has_glob(path)
            || !super::declared_scope_allows_path(&contract.scope, &contract.out_of_scope, path)
        {
            return Err(error(
                root,
                format!("task_authorization_path_outside_scope: {path}"),
            ));
        }
        let mut current = root.to_path_buf();
        for part in Path::new(path).components() {
            current.push(part.as_os_str());
            match std::fs::symlink_metadata(&current) {
                Ok(metadata) if metadata.file_type().is_symlink() => {
                    return Err(error(&current, "task_authorization_path_is_symlink"));
                }
                Ok(_) => (),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => break,
                Err(e) => return Err(error(&current, e.to_string())),
            }
        }
    }
    Ok(())
}

pub(crate) fn require_local_candidate_eligibility(
    root: &Path,
    contract: &Contract,
    runtime: &RuntimeContext,
    paths: &[String],
) -> Result<(), ObserverError> {
    let Some(policy) = contract
        .task_authorization_policy()
        .map_err(|e| error(root, e))?
    else {
        return Ok(());
    };
    let task = assess(root, &contract.work_item_id, contract, &policy, runtime)?;
    if task.state != "active" {
        return Err(error(root, format!("task_authorization_{}", task.state)));
    }
    if !policy
        .allowed_actions
        .iter()
        .any(|action| action == cockpit_protocol::FREEZE_LOCAL_CANDIDATE_ACTION)
    {
        return Err(error(
            root,
            "task_authorization_freeze_action_outside_scope",
        ));
    }
    if paths.is_empty() {
        return Err(error(root, "task_authorization_intent_outside_scope"));
    }
    check_task_paths(root, contract, paths)
}

pub(crate) fn task_policy_configured(root: &Path, wi: &str) -> Result<bool, ObserverError> {
    let path = own_path(root, wi, "contract")?;
    match std::fs::symlink_metadata(root.join(&path)) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(error(root, e.to_string())),
        Ok(_) => (),
    }
    let contract: Contract = serde_json::from_value(native_json(root, &path)?)
        .map_err(|e| error(root, e.to_string()))?;
    Ok(contract
        .task_authorization_policy()
        .map_err(|e| error(root, e))?
        .is_some())
}

pub(crate) fn reject_legacy_task_write(root: &Path, wi: &str) -> Result<(), ObserverError> {
    if task_policy_configured(root, wi)? {
        return Err(error(
            root,
            "task_authorization_caller_required: legacy write has no Runtime or caller context",
        ));
    }
    Ok(())
}

pub(crate) fn require_parallel_reservation_authority(
    root: &Path,
    wi: &str,
    runtime: Option<&RuntimeContext>,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
) -> Result<Option<DateTime<chrono::FixedOffset>>, ObserverError> {
    let relative = own_path(root, wi, "contract")?;
    let contract: Contract = serde_json::from_value(native_json(root, &relative)?)
        .map_err(|source| error(root, source.to_string()))?;
    let Some(policy) = contract
        .task_authorization_policy()
        .map_err(|source| error(root, source))?
    else {
        return Ok(None);
    };
    let runtime =
        runtime.ok_or_else(|| error(root, "parallel_slot_requires_current_runtime_and_caller"))?;
    require_task_caller(root, wi, cockpit_protocol::RESERVE_PARALLEL_SLOT_ACTION, runtime, caller)
        .map_err(|reason| error(root, format!(
            "parallel_slot_task_authority_unavailable: {reason}; request this Work Item's explicit reserve_parallel_slot authorization or proceed serially within its current authority"
        )))?;
    policy
        .expires_at
        .as_deref()
        .map(DateTime::parse_from_rfc3339)
        .transpose()
        .map_err(|source| error(root, source.to_string()))
}

pub(crate) fn require_parallel_reservation_window(
    root: &Path,
    deadline: Option<DateTime<chrono::FixedOffset>>,
) -> Result<(), ObserverError> {
    if deadline
        .is_some_and(|deadline| deadline_reached(deadline, authorization_deadline_observed_at()))
    {
        return Err(error(
            root,
            "parallel_slot_task_authority_expired; recheck this Work Item's current authority before retrying",
        ));
    }
    Ok(())
}

pub(crate) fn require_task_caller(
    root: &Path,
    wi: &str,
    action: &str,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
) -> Result<(), ObserverError> {
    require_task_caller_at_boundary(root, wi, action, runtime, caller, None)
}

pub(crate) fn require_recovery_successor_caller(
    root: &Path,
    successor: &str,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
    request: &cockpit_protocol::RecoveryDecisionReceipt,
) -> Result<(), ObserverError> {
    require_task_caller_at_boundary(
        root,
        successor,
        cockpit_protocol::RECORD_RECOVERY_DECISION_ACTION,
        runtime,
        caller,
        Some(request),
    )
}

fn require_task_caller_at_boundary(
    root: &Path,
    wi: &str,
    action: &str,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
    pending_recovery: Option<&cockpit_protocol::RecoveryDecisionReceipt>,
) -> Result<(), ObserverError> {
    let canonical_root = std::fs::canonicalize(root).map_err(|e| error(root, e.to_string()))?;
    let root = canonical_root.as_path();
    let relative = own_path(root, wi, "contract")?;
    let contract: Contract = serde_json::from_value(native_json(root, &relative)?)
        .map_err(|e| error(root, e.to_string()))?;
    let Some(policy) = contract
        .task_authorization_policy()
        .map_err(|e| error(root, e))?
    else {
        return Ok(());
    };
    if [
        "close",
        "close_after_review",
        "close_after_cleanup",
        "record_usage",
    ]
    .contains(&action)
    {
        return Ok(());
    }
    let task = assess_bound_grant(
        root,
        wi,
        &contract,
        &policy,
        runtime,
        true,
        pending_recovery,
    )?;
    if caller.is_none() && action == "run_preflight" && task.state == "owner_review_required" {
        return Ok(());
    }
    let caller = caller.ok_or_else(|| {
        error(
            root,
            format!("task_authorization_caller_required: {}", task.state),
        )
    })?;
    if caller.schema_version != 1
        || caller.actor != policy.agent_actor
        || caller.authority_source != policy.authority_source
        || caller.assurance != AssuranceLevel::SelfDeclared
    {
        return Err(error(root, "task_authorization_caller_mismatch"));
    }
    let closeout = task.state == "closeout_only"
        && policy
            .closeout_actions
            .iter()
            .any(|allowed| allowed == action);
    let delivery = task.state == "delivery_only"
        && cockpit_protocol::task_authorization_action(action).is_some_and(
            cockpit_protocol::TaskAuthorizationActionSpec::permits_delivery_continuation,
        );
    let active = task.state == "active";
    let explicit_action = policy
        .allowed_actions
        .iter()
        .any(|allowed| allowed == action);
    if !native_task_action_admitted!(active, closeout, delivery, explicit_action) {
        if !active && !closeout && !delivery {
            return Err(error(root, format!("task_authorization_{}", task.state)));
        }
        return Err(error(root, "task_authorization_action_outside_scope"));
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
enum ArchivedLocalDecisionPolicy {
    LocalSelfDeclared,
    AuthenticatedOwnerRequired,
    ConfiguredEvidenceUnavailable,
    LocalDecisionNotConfigured,
}

struct ArchivedRecoveryFacts {
    binding: cockpit_protocol::ArchivedRecoveryBinding,
    decision_policy: ArchivedLocalDecisionPolicy,
    contract: Contract,
}

fn archived_recovery_facts(
    root: &Path,
    wi: &str,
    request: &cockpit_protocol::ArchivedRecoveryRequest,
    runtime: &RuntimeContext,
) -> Result<ArchivedRecoveryFacts, ObserverError> {
    use cockpit_protocol::{ApprovalMode, ArchivedRecoveryOperation as Operation};
    super::validate_work_item_id(wi)?;
    let archive = Path::new(".ai/work-items/archive");
    let contract_path = archive.join(format!("{wi}.contract.json"));
    if !own_path(root, wi, "contract")?.starts_with(archive) {
        return Err(error(
            root,
            "archived_recovery_requires_an_immutable_archived_subject",
        ));
    }
    let contract_json = native_json(root, &contract_path)?;
    let contract: Contract =
        serde_json::from_value(contract_json.clone()).map_err(|e| error(root, e.to_string()))?;
    let manifest = native_json(root, &archive.join(format!("{wi}.archive.json")))?;
    let repo = super::repository_id(root).to_string();
    if contract.work_item_id != wi
        || contract.repository_id != repo
        || manifest["workItemId"] != wi
        || manifest["repositoryId"] != repo
        || manifest["state"] != "archived"
    {
        return Err(error(root, "archived_recovery_subject_identity_mismatch"));
    }
    let digest = |value: &Value| {
        cockpit_protocol::digest_json(value).map_err(|e| error(root, e.to_string()))
    };
    let subject_matches =
        |value: &Value| value["workItemId"] == wi && value["repositoryId"] == repo;
    let delegated_target = if request.operation == Operation::Reopen {
        super::archived_reopen::decode_target_intent(root, wi, &request.input)?
    } else {
        None
    };
    if let Some(target) = &delegated_target {
        super::archived_reopen::validate_target_contract(root, &contract, target)?;
    }
    let (value, related) = match request.operation {
        Operation::Reopen if subject_matches(&request.input) => (request.input.clone(), Vec::new()),
        Operation::RecordSuccessor if subject_matches(&request.input) => {
            let typed: cockpit_protocol::RecoveryDecisionReceipt =
                serde_json::from_value(request.input.clone())
                    .map_err(|e| error(root, e.to_string()))?;
            if !matches!(typed.decision.as_str(), "successor" | "supersede")
                || typed.predecessor_work_item_id != wi
            {
                return Err(error(
                    root,
                    "archived_recovery_requires_exact_successor_or_supersede_input",
                ));
            }
            let related = typed.successor_work_item_id.iter().cloned().collect();
            (
                serde_json::to_value(typed).map_err(|e| error(root, e.to_string()))?,
                related,
            )
        }
        Operation::RecordSelectedLineage => {
            let typed: cockpit_protocol::SelectedSuccessorLineageRecoveryReceipt =
                serde_json::from_value(request.input.clone())
                    .map_err(|e| error(root, e.to_string()))?;
            cockpit_protocol::validate_selected_successor_lineage_recovery(&typed)
                .map_err(|e| error(root, e.to_string()))?;
            if typed.root_work_item_id != wi || typed.repository_id != repo {
                return Err(error(root, "archived_recovery_lineage_root_mismatch"));
            }
            let related = typed
                .nodes
                .iter()
                .map(|node| node.work_item_id.clone())
                .filter(|node| node != wi)
                .collect::<Vec<_>>();
            (
                serde_json::to_value(typed).map_err(|e| error(root, e.to_string()))?,
                related,
            )
        }
        Operation::RecoverVerification
            if request.input == json!({"mode":"declared","stage":"task"})
                || request.input
                    == json!({"mode":"declared","stage":super::VerificationStage::PullRequest.as_str()}) =>
        {
            (request.input.clone(), Vec::new())
        }
        Operation::RecoverVerification
            if request.input["mode"] == "record_validated_result"
                && request
                    .input
                    .as_object()
                    .is_some_and(|fields| fields.len() == 2) =>
        {
            let observation: super::ArchivedVerificationRecoveryRequest =
                serde_json::from_value(request.input["request"].clone())
                    .map_err(|e| error(root, e.to_string()))?;
            (
                json!({"mode":"record_validated_result", "request":observation}),
                Vec::new(),
            )
        }
        _ => {
            return Err(error(
                root,
                "archived_recovery_request_identity_or_selector_invalid",
            ));
        }
    };
    let mut related_contracts = std::collections::BTreeMap::new();
    for id in related {
        super::validate_work_item_id(&id)?;
        if id.eq_ignore_ascii_case(wi) {
            return Err(error(root, "archived_recovery_target_must_be_distinct"));
        }
        let path = own_path(root, &id, "contract")?;
        match std::fs::symlink_metadata(root.join(&path)) {
            Ok(_) => {
                let target = native_json(root, &path)?;
                if target["workItemId"] != id || target["repositoryId"] != repo {
                    return Err(error(
                        root,
                        "archived_recovery_related_subject_identity_mismatch",
                    ));
                }
                related_contracts.insert(id, digest(&target)?);
            }
            Err(e)
                if e.kind() == std::io::ErrorKind::NotFound
                    && request.operation == Operation::RecordSuccessor => {}
            Err(e) => return Err(error(root, e.to_string())),
        }
    }
    let mut archive_evidence = std::collections::BTreeMap::new();
    let mut paths = [
        "archive.json",
        "contract.json",
        "summary.json",
        "outcome.json",
        "events.jsonl",
    ]
    .into_iter()
    .map(|suffix| format!(".ai/work-items/archive/{wi}.{suffix}"))
    .collect::<Vec<_>>();
    if request.operation == Operation::Reopen
        && delegated_target.is_none()
        && !super::archived_reopen::has_structured_ci_evidence(root, &request.input)?
    {
        let refs = request.input["failureEvidenceRefs"]
            .as_array()
            .ok_or_else(|| error(root, "archived_recovery_failure_evidence_required"))?;
        if refs.is_empty() || refs.len() > 32 {
            return Err(error(
                root,
                "archived_recovery_failure_evidence_count_invalid",
            ));
        }
        for value in refs {
            let relative = value
                .as_str()
                .filter(|path| !path.is_empty())
                .ok_or_else(|| error(root, "archived_recovery_failure_evidence_path_invalid"))?;
            if !relative.starts_with("https://") {
                let path = Path::new(relative);
                if path.is_absolute()
                    || path
                        .components()
                        .any(|part| !matches!(part, Component::Normal(_)))
                {
                    return Err(error(
                        root,
                        "archived_recovery_failure_evidence_path_invalid",
                    ));
                }
                let bytes = native_record_bytes(root, path)?;
                archive_evidence.insert(relative.into(), Digest::sha256_bytes(&bytes));
            }
        }
    }
    if request.operation == Operation::RecoverVerification {
        paths.push(format!(".ai/evidence/{wi}.verification.json"));
    }
    if request.operation == Operation::RecoverVerification
        && request.input["mode"] == "record_validated_result"
    {
        let summary = native_json(root, &archive.join(format!("{wi}.summary.json")))?;
        let raw_local_evidence = summary["evidenceClasses"]["items"]
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|item| item["evidence"].as_array().into_iter().flatten())
            .filter_map(|evidence| evidence["path"].as_str());
        for (index, path) in raw_local_evidence.enumerate() {
            if index >= 64 {
                return Err(error(root, "archived_recovery_evidence_count_exceeded"));
            }
            let bytes = native_record_bytes(root, Path::new(path))?;
            archive_evidence.insert(path.into(), Digest::sha256_bytes(&bytes));
        }
    }
    for path in paths {
        if let Some(bytes) = super::legacy_closeout_source::optional_read(root, &path)
            .map_err(|e| error(root, e.to_string()))?
        {
            archive_evidence.insert(path, Digest::sha256_bytes(&bytes));
        }
    }
    let git = cockpit_git::GitRepository::discover(root).map_err(|e| error(root, e.to_string()))?;
    let head = git
        .committed_head_bounded()
        .map_err(|e| error(root, e.to_string()))?;
    let policy_path = ".ai/policy.json";
    let project_policy_anchored =
        super::legacy_closeout_source::committed_record_matches(&git, &head, policy_path, false)
            == Some(true);
    let policy = super::effective_policy_for_contract(root, &contract)?;
    let rule = policy.as_ref().and_then(|policy| {
        policy
            .rules
            .iter()
            .find(|rule| rule.operation == request.operation.action())
    });
    let decision_policy = match rule {
        Some(rule)
            if rule.approval_mode == ApprovalMode::NoHumanApprovalForLowRisk
                && project_policy_anchored
                && rule.required_evidence
                    == [cockpit_protocol::LOCAL_ARCHIVED_RECOVERY_EVIDENCE] =>
        {
            ArchivedLocalDecisionPolicy::LocalSelfDeclared
        }
        Some(rule) if rule.approval_mode != ApprovalMode::NoHumanApprovalForLowRisk => {
            ArchivedLocalDecisionPolicy::AuthenticatedOwnerRequired
        }
        Some(rule) if !rule.required_evidence.is_empty() && project_policy_anchored => {
            ArchivedLocalDecisionPolicy::ConfiguredEvidenceUnavailable
        }
        _ => ArchivedLocalDecisionPolicy::LocalDecisionNotConfigured,
    };
    let policy_digest = policy
        .as_ref()
        .map(|policy| {
            serde_json::to_value(policy)
                .map_err(|e| error(root, e.to_string()))
                .and_then(|value| digest(&value))
        })
        .transpose()?;
    let snapshot = git.snapshot().map_err(|e| error(root, e.to_string()))?;
    if snapshot.head.as_deref() != Some(&head) {
        return Err(error(
            root,
            "archived_recovery_head_changed_during_planning",
        ));
    }
    let binding = cockpit_protocol::ArchivedRecoveryBinding {
        schema_version: 1,
        repository_id: repo,
        work_item_id: wi.into(),
        operation: request.operation,
        request_digest: digest(&value)?,
        archive_manifest_digest: digest(&manifest)?,
        contract_digest: digest(&contract_json)?,
        related_contracts,
        archive_evidence,
        policy_digest,
        snapshot_digest: super::snapshot_digest(&snapshot)?,
        runtime_digest: runtime.runtime_digest.clone(),
    };
    Ok(ArchivedRecoveryFacts {
        binding,
        decision_policy,
        contract,
    })
}

fn archive_binding_digest(
    root: &Path,
    binding: &cockpit_protocol::ArchivedRecoveryBinding,
) -> Result<Digest, ObserverError> {
    let value = serde_json::to_value(binding).map_err(|e| error(root, e.to_string()))?;
    cockpit_protocol::digest_json(&value).map_err(|e| error(root, e.to_string()))
}

fn archived_decision_path(wi: &str, digest: &Digest, revoked: bool) -> PathBuf {
    let key = digest.as_str().trim_start_matches("sha256:");
    let suffix = if revoked { ".revoked" } else { "" };
    PathBuf::from(format!(
        ".ai/decisions/{wi}.archived-recovery-authorization.{key}{suffix}.json"
    ))
}

fn archived_approval_content_is_valid(
    receipt: &Value,
    key: &Digest,
    admitted_at: DateTime<chrono::FixedOffset>,
) -> bool {
    use archived_recovery_decision_rule::archived_approval_evidence_matches;
    archived_approval_evidence_matches!(
        receipt["schemaVersion"].as_u64(),
        receipt["bindingDigest"].as_str() => key.as_str(),
        receipt["decision"].as_str() => "approve",
        receipt["provenance"].as_str() => "local_self_declared",
        receipt["ownerIdentityVerified"].as_bool(),
        receipt["recordedBy"].as_str(),
        receipt["reason"].as_str(),
        receipt["expiresAt"].as_str().and_then(|value| DateTime::parse_from_rfc3339(value).ok()),
        admitted_at,
        |value: &str| !value.trim().is_empty(),
        |left: &str, right: &str| left == right
    )
}

pub(super) fn recorded_archived_reopen_approval(
    root: &Path,
    wi: &str,
    key: &Digest,
    input: &Value,
    admitted_at: DateTime<chrono::FixedOffset>,
) -> Result<cockpit_protocol::ArchivedRecoveryBinding, ObserverError> {
    let receipt = native_json(root, &archived_decision_path(wi, key, false))?;
    let binding: cockpit_protocol::ArchivedRecoveryBinding =
        serde_json::from_value(receipt["binding"].clone())
            .map_err(|error| self::error(root, error.to_string()))?;
    let digest = cockpit_protocol::digest_json(input).map_err(|e| error(root, e.to_string()))?;
    if binding.repository_id != super::repository_id(root).to_string()
        || binding.work_item_id != wi
        || binding.request_digest != digest
        || binding.operation != cockpit_protocol::ArchivedRecoveryOperation::Reopen
        || archive_binding_digest(root, &binding)? != *key
        || !archived_approval_content_is_valid(&receipt, key, admitted_at)
    {
        return Err(error(
            root,
            "durable strict reopen does not bind an exact existing archived approval",
        ));
    }
    Ok(binding)
}

fn archived_decision_present(root: &Path, path: &Path) -> Result<bool, ObserverError> {
    match std::fs::symlink_metadata(root.join(path)) {
        Ok(meta) if meta.is_file() && !meta.file_type().is_symlink() => Ok(true),
        Ok(_) => Err(error(
            root,
            "archived_recovery_authorization_file_untrusted",
        )),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(error(root, e.to_string())),
    }
}

fn require_archived_local_caller(
    root: &Path,
    facts: &ArchivedRecoveryFacts,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
) -> Result<(), ObserverError> {
    require_archived_local_caller_and_owner(root, facts, runtime, caller).map(|_| ())
}

pub(super) fn require_delegated_reopen_owner(
    root: &Path,
    wi: &str,
    request: &cockpit_protocol::ArchivedRecoveryRequest,
    runtime: &RuntimeContext,
    caller: &cockpit_protocol::TaskAuthorizationCaller,
) -> Result<ArchivedReopenOwner, ObserverError> {
    let facts = archived_recovery_facts(root, wi, request, runtime)?;
    require_archived_local_caller_and_owner(root, &facts, runtime, Some(caller))
}

fn require_archived_local_caller_and_owner(
    root: &Path,
    facts: &ArchivedRecoveryFacts,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
) -> Result<ArchivedReopenOwner, ObserverError> {
    let wi = &facts.binding.work_item_id;
    let policy = facts
        .contract
        .task_authorization_policy()
        .map_err(|e| error(root, e))?
        .ok_or_else(|| error(root, "archived_recovery_task_policy_missing"))?;
    let (task, owner) =
        assess_bound_grant_and_owner(root, wi, &facts.contract, &policy, runtime, true, None)?;
    let caller = caller.ok_or_else(|| {
        error(
            root,
            "task_authorization_caller_required: use request-scoped --task-caller or taskCaller",
        )
    })?;
    if caller.schema_version != 1
        || caller.actor != policy.agent_actor
        || caller.authority_source != policy.authority_source
        || caller.assurance != AssuranceLevel::SelfDeclared
    {
        return Err(error(root, "task_authorization_caller_mismatch"));
    }
    if !matches!(task.state.as_str(), "delivery_only" | "closeout_only") {
        return Err(error(root, format!("task_authorization_{}", task.state)));
    }
    owner.ok_or_else(|| error(root, "archived_recovery_owner_review_unavailable"))
}

fn archived_recovery_hold(
    root: &Path,
    policy: ArchivedLocalDecisionPolicy,
    action: &str,
) -> ObserverError {
    let detail = match policy {
        ArchivedLocalDecisionPolicy::AuthenticatedOwnerRequired => {
            "configured approval requires independently authenticated owner evidence; no supported local verifier is configured"
        }
        ArchivedLocalDecisionPolicy::ConfiguredEvidenceUnavailable => {
            "the configured recovery evidence is not recognized by the local decision route"
        }
        ArchivedLocalDecisionPolicy::LocalDecisionNotConfigured => {
            "the effective project policy has not explicitly allowed locally self-declared recovery decisions"
        }
        ArchivedLocalDecisionPolicy::LocalSelfDeclared => {
            "no current approval for this exact archived operation was found"
        }
    };
    error(
        root,
        format!(
            "archived_recovery_held: {action}: {detail}; inspect archivedRecoveryPlan through work-item controls; preserve the archive and continue independent work"
        ),
    )
}

pub(crate) fn plan_exact_archived_recovery(
    root: &Path,
    wi: &str,
    request: &Value,
    runtime: &RuntimeContext,
) -> Result<Value, ObserverError> {
    let request: cockpit_protocol::ArchivedRecoveryRequest =
        serde_json::from_value(request.clone()).map_err(|e| error(root, e.to_string()))?;
    let facts = archived_recovery_facts(root, wi, &request, runtime)?;
    let digest = archive_binding_digest(root, &facts.binding)?;
    let approved = archived_decision_present(root, &archived_decision_path(wi, &digest, false))?;
    let revoked = archived_decision_present(root, &archived_decision_path(wi, &digest, true))?;
    Ok(json!({
        "state":"read_only",
        "binding":facts.binding,
        "bindingDigest":digest,
        "action":request.operation.action(),
        "decisionPolicy":facts.decision_policy,
        "recordedApprovalExists":approved,
        "recordedWithdrawalExists":revoked,
        "ownerIdentityVerified":false,
        "archivedExecutionSupported":request.operation != cockpit_protocol::ArchivedRecoveryOperation::RecoverVerification
            || request.input == json!({"mode":"declared","stage":super::VerificationStage::PullRequest.as_str()}),
        "request":request,
        "nextAction":if facts.decision_policy == ArchivedLocalDecisionPolicy::LocalSelfDeclared {
            "Submit an explicit archivedRecoveryDecision for this exact binding through work-item controls. It is self-declared local evidence, not identity authentication."
        } else {
            "Do not retry the mutation. Preserve the archive and continue independent work; satisfy the existing configured authority boundary."
        }
    }))
}

pub(crate) fn record_exact_archived_recovery_decision(
    root: &Path,
    wi: &str,
    value: &Value,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
) -> Result<Value, ObserverError> {
    use archived_recovery_decision_rule::{
        archived_approval_expiry_in_window, archived_approval_is_live,
        archived_approval_policy_permits_recording, archived_decision_binding_is_valid,
        archived_decision_bytes_match, archived_withdrawal_is_bound,
    };
    use cockpit_protocol::ArchivedRecoveryDecisionKind::{Approve, Revoke};
    let decision: cockpit_protocol::ArchivedRecoveryDecision =
        serde_json::from_value(value.clone()).map_err(|e| error(root, e.to_string()))?;
    let facts = archived_recovery_facts(root, wi, &decision.request, runtime)?;
    let digest = archive_binding_digest(root, &facts.binding)?;
    if !archived_decision_binding_is_valid!(
        decision => digest,
        |value: &str| !value.trim().is_empty(),
        |left: &Digest, right: &Digest| left == right
    ) {
        return Err(error(
            root,
            "archived_recovery_authorization_binding_invalid_or_stale",
        ));
    }
    require_archived_local_caller(root, &facts, runtime, caller)?;
    let approved_path = archived_decision_path(wi, &digest, false);
    let revoked_path = archived_decision_path(wi, &digest, true);
    let expires_at = match decision.decision {
        Approve => {
            if !archived_approval_policy_permits_recording!(
                facts.decision_policy => ArchivedLocalDecisionPolicy::LocalSelfDeclared
            ) {
                return Err(archived_recovery_hold(
                    root,
                    facts.decision_policy,
                    decision.request.operation.action(),
                ));
            }
            if !archived_approval_is_live!(archived_decision_present(root, &revoked_path)?) {
                return Err(error(root, "archived_recovery_authorization_revoked"));
            }
            let expires = decision
                .expires_at
                .as_deref()
                .and_then(|value| DateTime::parse_from_rfc3339(value).ok())
                .filter(|expires| {
                    archived_approval_expiry_in_window!(
                        *expires,
                        Utc::now(),
                        Utc::now() + chrono::Duration::hours(24)
                    )
                })
                .ok_or_else(|| {
                    error(
                        root,
                        "archived_recovery_approval_requires_expiry_within_24_hours",
                    )
                })?;
            Some(expires.to_rfc3339())
        }
        Revoke => {
            if !archived_withdrawal_is_bound!(
                decision.expires_at.as_ref() => archived_decision_present(root, &approved_path)?
            ) {
                return Err(error(
                    root,
                    "archived_recovery_withdrawal_requires_an_exact_recorded_approval",
                ));
            }
            None
        }
    };
    let destination = if decision.decision == Approve {
        &approved_path
    } else {
        &revoked_path
    };
    let body = json!({
        "schemaVersion":1, "binding":facts.binding, "bindingDigest":digest,
        "decision":decision.decision, "recordedBy":decision.recorded_by,
        "reason":decision.reason, "expiresAt":expires_at,
        "provenance":"local_self_declared", "ownerIdentityVerified":false
    });
    let bytes = serde_json::to_vec_pretty(&body).map_err(|e| error(root, e.to_string()))?;
    if !archived_decision_bytes_match!(
        super::publish_immutable_bytes_no_replace(&root.join(destination), &bytes, 1024 * 1024)?,
        bytes,
        |left: Vec<u8>, right: Vec<u8>| left == right
    ) {
        return Err(error(
            root,
            "archived_recovery_authorization_already_recorded_with_different_values",
        ));
    }
    Ok(body)
}

pub(crate) fn archived_recovery_governance_required(
    root: &Path,
    wi: &str,
    operation: cockpit_protocol::ArchivedRecoveryOperation,
) -> Result<bool, ObserverError> {
    if task_policy_configured(root, wi)? {
        return Ok(true);
    }
    let path = own_path(root, wi, "contract")?;
    match fs::symlink_metadata(root.join(&path)) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(source) => return Err(error(root, source.to_string())),
        Ok(_) => (),
    }
    let contract: Contract = serde_json::from_value(native_json(root, &path)?)
        .map_err(|e| error(root, e.to_string()))?;
    Ok(
        super::effective_policy_for_contract(root, &contract)?.is_some_and(|policy| {
            policy.rules.iter().any(|rule| {
                rule.operation == operation.action()
                    && (rule.approval_mode
                        != cockpit_protocol::ApprovalMode::NoHumanApprovalForLowRisk
                        || !rule.required_evidence.is_empty())
            })
        }),
    )
}

pub(crate) fn require_exact_archived_recovery(
    root: &Path,
    wi: &str,
    request: &cockpit_protocol::ArchivedRecoveryRequest,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
) -> Result<(), ObserverError> {
    exact_archived_recovery_binding(root, wi, request, runtime, caller).map(|_| ())
}

pub(super) fn require_strict_archived_recovery(
    root: &Path,
    wi: &str,
    request: &cockpit_protocol::ArchivedRecoveryRequest,
    runtime: &RuntimeContext,
    caller: &cockpit_protocol::TaskAuthorizationCaller,
) -> Result<Digest, ObserverError> {
    exact_archived_recovery_binding(root, wi, request, runtime, Some(caller))?.ok_or_else(|| {
        error(
            root,
            "delegated reopen requires local exact archived approval",
        )
    })
}

fn exact_archived_recovery_binding(
    root: &Path,
    wi: &str,
    request: &cockpit_protocol::ArchivedRecoveryRequest,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
) -> Result<Option<Digest>, ObserverError> {
    if !archived_recovery_governance_required(root, wi, request.operation)? {
        return Ok(None);
    }
    let has_task_policy = task_policy_configured(root, wi)?;
    if caller.is_none() && has_task_policy {
        return Err(error(
            root,
            "task_authorization_caller_required: use request-scoped --task-caller or taskCaller",
        ));
    }
    let facts = archived_recovery_facts(root, wi, request, runtime)?;
    if matches!(
        facts.decision_policy,
        ArchivedLocalDecisionPolicy::AuthenticatedOwnerRequired
            | ArchivedLocalDecisionPolicy::ConfiguredEvidenceUnavailable
    ) {
        return Err(archived_recovery_hold(
            root,
            facts.decision_policy,
            request.operation.action(),
        ));
    }
    if !has_task_policy {
        return Err(archived_recovery_hold(
            root,
            facts.decision_policy,
            request.operation.action(),
        ));
    }
    if facts.decision_policy == ArchivedLocalDecisionPolicy::LocalDecisionNotConfigured
        && request.operation != cockpit_protocol::ArchivedRecoveryOperation::RecoverVerification
        && require_task_caller(root, wi, request.operation.action(), runtime, caller).is_ok()
    {
        return Ok(None);
    }
    require_archived_local_caller(root, &facts, runtime, caller)?;
    if facts.decision_policy != ArchivedLocalDecisionPolicy::LocalSelfDeclared {
        return Err(archived_recovery_hold(
            root,
            facts.decision_policy,
            request.operation.action(),
        ));
    }
    let key = archive_binding_digest(root, &facts.binding)?;
    if archived_decision_present(root, &archived_decision_path(wi, &key, true))? {
        return Err(error(root, "archived_recovery_authorization_revoked"));
    }
    let approved = archived_decision_path(wi, &key, false);
    if !archived_decision_present(root, &approved)? {
        return Err(archived_recovery_hold(
            root,
            facts.decision_policy,
            request.operation.action(),
        ));
    }
    let receipt = native_json(root, &approved)?;
    if receipt["binding"] != json!(facts.binding)
        || !archived_approval_content_is_valid(&receipt, &key, Utc::now().fixed_offset())
    {
        return Err(error(
            root,
            "archived_recovery_authorization_stale_invalid_or_expired",
        ));
    }
    Ok(Some(key))
}

pub(crate) fn current_archived_execution_binding(
    root: &Path,
    wi: &str,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
) -> Result<Digest, ObserverError> {
    let request = cockpit_protocol::ArchivedRecoveryRequest {
        operation: cockpit_protocol::ArchivedRecoveryOperation::RecoverVerification,
        input: json!({"mode":"declared","stage":super::VerificationStage::PullRequest.as_str()}),
    };
    exact_archived_recovery_binding(root, wi, &request, runtime, caller)?.ok_or_else(|| {
        error(
            root,
            "archive execution requires an exact current authorization binding",
        )
    })
}

pub(crate) fn current_gitlab_finalization_grant(
    root: &Path,
    wi: &str,
    contract: &Contract,
    runtime: &RuntimeContext,
) -> Result<cockpit_core::Digest, ObserverError> {
    let policy = contract
        .task_authorization_policy()
        .map_err(|e| error(root, e))?
        .ok_or_else(|| {
            error(
                root,
                "GitLab finalization requires an owner-bound task policy",
            )
        })?;
    let grant = assess(root, wi, contract, &policy, runtime)?;
    if !matches!(
        grant.state.as_str(),
        "active" | "delivery_only" | "closeout_only"
    ) {
        return Err(error(
            root,
            format!(
                "GitLab finalization requires current task authority: {}",
                grant.state
            ),
        ));
    }
    grant
        .grant_id
        .ok_or_else(|| error(root, "GitLab finalization requires an owner-bound grant"))
}

pub(crate) fn validate_persisted_gitlab_finalization_grant(
    root: &Path,
    wi: &str,
    contract: &Contract,
    runtime: &RuntimeContext,
    recorded_at: chrono::DateTime<chrono::FixedOffset>,
    expected: &cockpit_core::Digest,
) -> Result<(), ObserverError> {
    let policy = contract
        .task_authorization_policy()
        .map_err(|e| error(root, e))?
        .ok_or_else(|| {
            error(
                root,
                "GitLab finalization requires an owner-bound task policy",
            )
        })?;
    if !policy
        .allowed_actions
        .iter()
        .any(|action| action == "record_finalization")
        || policy.expires_at.as_deref().is_some_and(|deadline| {
            DateTime::parse_from_rfc3339(deadline).map_or(true, |deadline| deadline <= recorded_at)
        })
    {
        return Err(error(
            root,
            "persisted GitLab finalization was outside the declared task authority",
        ));
    }
    let grant = assess_bound_grant(root, wi, contract, &policy, runtime, false, None)?;
    if grant.grant_id.as_ref() != Some(expected) {
        return Err(error(
            root,
            "persisted GitLab finalization is bound to a different task grant",
        ));
    }
    if read_termination(root, wi, &grant, &policy)?.is_some_and(|record| {
        record["recordedAt"]
            .as_str()
            .and_then(|time| DateTime::parse_from_rfc3339(time).ok())
            .is_none_or(|time| time <= recorded_at)
    }) {
        return Err(error(
            root,
            "persisted GitLab finalization follows termination of the grant",
        ));
    }
    Ok(())
}

pub fn task_authorization_timeout(
    root: &Path,
    wi: &str,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
    authorized_ceiling: u64,
) -> Result<u64, ObserverError> {
    if !(1..=cockpit_protocol::MAX_VERIFICATION_TIMEOUT_SECONDS).contains(&authorized_ceiling) {
        return Err(error(root, "task_authorization_invalid_execution_ceiling"));
    }
    require_task_caller(root, wi, "run_verification", runtime, caller)?;
    let root = std::fs::canonicalize(root).map_err(|e| error(root, e.to_string()))?;
    let contract: Contract =
        serde_json::from_value(native_json(&root, &own_path(&root, wi, "contract")?)?)
            .map_err(|e| error(&root, e.to_string()))?;
    let Some(deadline) = contract
        .task_authorization_policy()
        .map_err(|e| error(&root, e))?
        .and_then(|policy| policy.expires_at)
    else {
        return Ok(authorized_ceiling);
    };
    let deadline =
        DateTime::parse_from_rfc3339(&deadline).map_err(|e| error(&root, e.to_string()))?;
    let remaining = (deadline.with_timezone(&Utc) - Utc::now()).num_seconds();
    if remaining < 1 {
        return Err(error(
            &root,
            "task_authorization_deadline_before_next_spawn",
        ));
    }
    Ok(authorized_ceiling.min(remaining as u64))
}

pub(crate) fn require_declared_task_command(
    root: &Path,
    request: &super::RepositoryVerificationRequest,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
) -> Result<(), ObserverError> {
    let Some(wi) = request.work_item_id.as_deref() else {
        return Ok(());
    };
    require_task_caller(root, wi, "run_verification", runtime, caller)?;
    let contract: Contract =
        serde_json::from_value(native_json(root, &own_path(root, wi, "contract")?)?)
            .map_err(|e| error(root, e.to_string()))?;
    if contract
        .task_authorization_policy()
        .map_err(|e| error(root, e))?
        .is_none()
    {
        return Ok(());
    }
    if request.runtime_digest != runtime.runtime_digest.to_string() {
        return Err(error(root, "task_authorization_command_runtime_mismatch"));
    }
    for declaration in &contract.verification {
        let raw = match declaration {
            cockpit_protocol::VerificationDeclaration::Legacy(command) => command,
            cockpit_protocol::VerificationDeclaration::Check(check) => &check.check,
        };
        let (program, args) =
            cockpit_protocol::parse_verification_argv(raw).map_err(|e| error(root, e))?;
        let replace = |token: String| {
            if token == "<repo>" {
                root.to_string_lossy().into_owned()
            } else {
                token
            }
        };
        let mut declared = request.clone();
        declared.program = replace(program);
        declared.args = args.into_iter().map(replace).collect();
        if declared.program == request.program && declared.args == request.args {
            return Ok(());
        }
        if declared.program == "cargo" && declared.args.iter().any(|arg| arg == "--workspace") {
            let plan = super::plan_repository_verification(root, &declared)?;
            if plan
                .requests
                .iter()
                .any(|planned| planned.program == request.program && planned.args == request.args)
            {
                return Ok(());
            }
        }
    }
    Err(error(
        root,
        "task_authorization_command_outside_owner_verification",
    ))
}

#[cfg(test)]
std::thread_local! {
    pub(crate) static AUTHORIZATION_DEADLINE_TEST_TIME: std::cell::Cell<Option<DateTime<Utc>>> =
        const { std::cell::Cell::new(None) };
}

fn authorization_deadline_observed_at() -> DateTime<Utc> {
    #[cfg(test)]
    if let Some(time) = AUTHORIZATION_DEADLINE_TEST_TIME.get() {
        return time;
    }
    Utc::now()
}

fn deadline_reached(deadline: DateTime<chrono::FixedOffset>, current: DateTime<Utc>) -> bool {
    current >= deadline
}

#[cfg(test)]
mod deadline_tests {
    #[test]
    fn exact_declared_deadline_stops_authority_at_equality() {
        let deadline = chrono::DateTime::parse_from_rfc3339("2030-01-01T09:00:00+09:00").unwrap();
        let instant = deadline.with_timezone(&chrono::Utc);
        assert!(!super::deadline_reached(
            deadline,
            instant - chrono::Duration::nanoseconds(1)
        ));
        assert!(super::deadline_reached(deadline, instant));
        assert!(super::deadline_reached(
            deadline,
            instant + chrono::Duration::nanoseconds(1)
        ));
    }
}
