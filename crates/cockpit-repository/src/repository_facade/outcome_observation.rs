use super::*;
use cockpit_protocol::probe_outcome::{
    ProbeOutcomeBinding, ProbeOutcomeSummary, project_probe_outcome,
};

pub(crate) fn outcome_v2_internal(
    root: &Path,
    work_item_id: &str,
    current_runtime: Option<&RuntimeContext>,
) -> Result<OutcomeV2, ObserverError> {
    lifecycle_lock_guard::read_committed(root, work_item_id, |root| {
        let outcome = outcome_v2_in_view(root, work_item_id, current_runtime, None)?;
        Ok(outcome_with_finish_publication_notice(
            root,
            outcome,
            current_runtime,
        ))
    })
}

pub(crate) const ORDINARY_FINISH_PENDING_VIEW: &str = "ordinary_finish_publication_not_committed";

pub(crate) fn outcome_with_finish_publication_notice(
    root: &Path,
    mut outcome: OutcomeV2,
    runtime: Option<&RuntimeContext>,
) -> OutcomeV2 {
    use lifecycle_lock_guard::ordinary_finish::{self, Observation};
    if outcome.historical_status.is_some() {
        return outcome;
    }
    let problem = match ordinary_finish::observe(root, &outcome.work_item_id, runtime) {
        Ok(Observation::Absent | Observation::Complete) => return outcome,
        Ok(Observation::Invalidated) => {
            outcome.decision_state = Some(DecisionState::Red);
            outcome.summary = "This Work Item was invalidated before finish. Original evidence is retained; start a fresh Work Item without reusing authority or replaying an unknown effect.".into();
            outcome.unknowns.push("ordinary_finish_invalidated".into());
            outcome.unknowns.push(ORDINARY_FINISH_PENDING_VIEW.into());
            outcome.task_outcome_report = None;
            outcome.probe_summary = None;
            outcome.finalization = None;
            return outcome;
        }
        Ok(Observation::Pending) => false,
        Err(_) => true,
    };
    outcome.state = if problem {
        OutcomeState::Unknown
    } else {
        OutcomeState::Partial
    };
    if outcome.decision_state != Some(DecisionState::Red) {
        outcome.decision_state = Some(if problem {
            DecisionState::Red
        } else {
            DecisionState::Yellow
        });
    }
    outcome.summary = if problem {
        "The finish publication could not be confirmed; its outputs are not a completed result."
    } else {
        "The native finish publication is pending; the final Work Item Summary has not been committed."
    }.into();
    outcome.unknowns.push(ORDINARY_FINISH_PENDING_VIEW.into());
    outcome.task_outcome_report = None;
    outcome.probe_summary = None;
    outcome.finalization = None;
    outcome
}

pub(crate) fn outcome_v2_internal_with_snapshot(
    root: &Path,
    work_item_id: &str,
    current_runtime: Option<&RuntimeContext>,
    snapshot_override: Option<(&RepositorySnapshot, &Digest)>,
) -> Result<OutcomeV2, ObserverError> {
    lifecycle_lock_guard::read_committed(root, work_item_id, |root| {
        outcome_v2_in_view(root, work_item_id, current_runtime, snapshot_override)
    })
}

pub(crate) fn outcome_v2_in_view(
    root: &Path,
    work_item_id: &str,
    current_runtime: Option<&RuntimeContext>,
    snapshot_override: Option<(&RepositorySnapshot, &Digest)>,
) -> Result<OutcomeV2, ObserverError> {
    outcome_v2_internal_with_snapshot_and_hook(
        root,
        work_item_id,
        current_runtime,
        snapshot_override,
        &mut || {},
    )
}

#[cfg(test)]
pub(crate) fn outcome_v2_internal_with_archive_hook(
    root: &Path,
    work_item_id: &str,
    after_outer_digest_checks: &mut dyn FnMut(),
) -> Result<OutcomeV2, ObserverError> {
    outcome_v2_internal_with_snapshot_and_hook(
        root,
        work_item_id,
        None,
        None,
        after_outer_digest_checks,
    )
}

pub(crate) fn has_unconfirmed_finish_diagnostic(
    root: &Path,
    work_item_id: &str,
    repository_id: &str,
) -> bool {
    active_finish_diagnostic(root, work_item_id, repository_id).is_some()
}

fn active_finish_diagnostic(
    root: &Path,
    work_item_id: &str,
    repository_id: &str,
) -> Option<serde_json::Value> {
    read_active_finish_record(root, work_item_id, repository_id)
        .filter(|record| record["state"] == "blocked")
}

fn read_active_finish_record(
    root: &Path,
    work_item_id: &str,
    repository_id: &str,
) -> Option<serde_json::Value> {
    let pinned = legacy_closeout_source::PinnedRoot::open(root).ok()?;
    let mut directory = pinned.directory().ok()?;
    let mut path = root.to_path_buf();
    for name in [".ai", "work-items", "active"] {
        path.push(name);
        directory = open_cap_directory_nofollow_strict(&directory, name, &path).ok()?;
    }
    let name = format!("{work_item_id}.outcome.json");
    path.push(&name);
    let bytes =
        legacy_closeout_source::read_regular_cap_bounded(&directory, &name, &path, 64 * 1024)
            .ok()?;
    pinned.require_current().ok()?;
    let value: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    (value["repositoryId"] == repository_id && value["workItemId"] == work_item_id).then_some(value)
}

fn current_finish_probe_summary(
    root: &Path,
    contract_path: &Path,
    contract: &Contract,
    summary: &serde_json::Value,
    source_snapshot_digest: impl FnOnce() -> Option<Digest>,
) -> Option<Box<cockpit_protocol::probe_outcome::ProbeOutcomeSummary>> {
    if summary["state"] != "finish_ready" {
        return None;
    }
    let expected = summary
        .pointer("/lifecycleFacts/finish/probeSummaryDigest")?
        .as_str()?;
    let record = read_active_finish_record(root, &contract.work_item_id, &contract.repository_id)?;
    if record["state"] != "finish_ready" {
        return None;
    }
    let report = recorded_finish_probe_summary(&record, expected)?;
    let binding = crate::project_governance::linked_submission_binding(
        root,
        contract_path,
        &source_snapshot_digest()?,
    )
    .ok()?;
    project_probe_outcome(
        &ProbeOutcomeBinding {
            repository_id: contract.repository_id.clone(),
            work_item_id: contract.work_item_id.clone(),
            contract_digest: binding.contract_digest,
            source_snapshot_digest: binding.source_snapshot_digest,
            declaration_policy_digest: binding.project_policy_digest?,
        },
        report.facts(),
    )
    .map(Box::new)
}

fn recorded_finish_probe_summary(
    record: &serde_json::Value,
    expected: &str,
) -> Option<ProbeOutcomeSummary> {
    let report = serde_json::from_value(record.get("probeSummary")?.clone()).ok()?;
    (cockpit_protocol::digest_json(&report).ok()?.as_str() == expected).then_some(report)
}

pub(crate) fn frozen_finish_probe_summary(
    verified: &VerifiedArchiveArtifacts,
) -> Option<Box<ProbeOutcomeSummary>> {
    let expected = verified
        .archived_summary
        .pointer("/lifecycleFacts/finish/probeSummaryDigest")?
        .as_str()?;
    let report = recorded_finish_probe_summary(&verified.archived_outcome, expected)?;
    let task = verified.task_outcome_report.as_ref()?;
    let declaration = &report.facts().binding.declaration_policy_digest;
    project_probe_outcome(
        &ProbeOutcomeBinding {
            repository_id: task.bindings.repository_id.clone(),
            work_item_id: task.bindings.work_item_id.clone(),
            contract_digest: verified.archived_contract_digest.clone(),
            source_snapshot_digest: task.bindings.repository_snapshot_digest.clone()?,
            declaration_policy_digest: declaration.clone(),
        },
        report.facts(),
    )
    .map(Box::new)
}

pub(crate) fn outcome_v2_internal_with_snapshot_and_hook(
    root: &Path,
    work_item_id: &str,
    current_runtime: Option<&RuntimeContext>,
    snapshot_override: Option<(&RepositorySnapshot, &Digest)>,
    after_outer_digest_checks: &mut dyn FnMut(),
) -> Result<OutcomeV2, ObserverError> {
    validate_work_item_id(work_item_id)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let active = root.join(".ai/work-items/active");
    let archive = root.join(".ai/work-items/archive");
    let contract_path = [
        active.join(format!("{work_item_id}.contract.json")),
        archive.join(format!("{work_item_id}.contract.json")),
    ]
    .into_iter()
    .find(|path| path.is_file())
    .ok_or_else(|| ObserverError::State {
        path: active.join(format!("{work_item_id}.contract.json")),
        message: "work item contract not found".into(),
    })?;
    let contract = read_contract(&contract_path)?;
    let effective_resource_context = effective_resource_context(&root, work_item_id, &contract)?;
    let mut _owned_snapshot = None;
    let snapshot;
    let provided_snapshot_digest = snapshot_override.map(|(_, digest)| digest);
    if let Some((provided_snapshot, _)) = snapshot_override {
        snapshot = provided_snapshot;
    } else {
        let git =
            cockpit_git::GitRepository::discover(&root).map_err(|error| ObserverError::State {
                path: root.clone(),
                message: error.to_string(),
            })?;
        let captured_snapshot = git.snapshot().map_err(|error| ObserverError::State {
            path: root.clone(),
            message: error.to_string(),
        })?;
        _owned_snapshot = Some(captured_snapshot);
        snapshot = _owned_snapshot.as_ref().expect("captured snapshot");
    }
    let evidence_ref = format!(".ai/evidence/{work_item_id}.verification.json");
    let archived = contract_path
        .parent()
        .is_some_and(|path| path.ends_with("archive"));
    let retirement_state = if archived {
        let manifest_path = archive.join(format!("{work_item_id}.archive.json"));
        read_json(&manifest_path)
            .ok()
            .and_then(|manifest| manifest.get("state").cloned())
            .and_then(|state| state.as_str().map(str::to_owned))
            .filter(|state| matches!(state.as_str(), "retired" | "replaced"))
    } else {
        None
    };
    let legacy = legacy_verification_evidence(&root, work_item_id);
    let historical_runtime = archived
        && current_runtime.is_some()
        && verification_evidence_state_in_view(
            &root,
            &contract,
            snapshot,
            true,
            None,
            provided_snapshot_digest,
        )? == EvidenceState::Complete
        && verification_evidence_state_in_view(
            &root,
            &contract,
            snapshot,
            true,
            current_runtime,
            provided_snapshot_digest,
        )? != EvidenceState::Complete;
    let archived_revalidation = if archived {
        let decision = load_recovery_decision(&root, work_item_id, current_runtime)
            .ok()
            .flatten();
        decision.filter(|decision| {
            decision.successor_binding_mode.as_deref() == Some("contract_amendment_revalidation")
                && decision
                    .current_contract_digest
                    .as_ref()
                    .is_some_and(|digest| {
                        contract_digest(&contract_path).ok().as_ref() == Some(digest)
                    })
                && decision
                    .current_contract_digest
                    .as_ref()
                    .is_some_and(|digest| digest != &decision.predecessor_contract_digest)
                && decision
                    .predecessor_verification_evidence_digest
                    .as_ref()
                    .is_some_and(|evidence_digest| {
                        validate_archived_revalidation_evidence(
                            &root,
                            work_item_id,
                            &decision.predecessor_contract_digest,
                            evidence_digest,
                        )
                        .is_ok()
                    })
        })
    } else {
        None
    };
    let historical = legacy
        || historical_runtime
        || archived_revalidation.is_some()
        || retirement_state.is_some();
    let evidence_state = if historical {
        None
    } else {
        Some(verification_evidence_state_in_view(
            &root,
            &contract,
            snapshot,
            archived,
            current_runtime,
            provided_snapshot_digest,
        )?)
    };
    let (mut state, mut decision_state, mut summary, mut evidence_unknown) = if historical {
        (
            OutcomeState::NotReady,
            DecisionState::Yellow,
            if retirement_state.is_some() {
                "This Work Item was retired or replaced; its original bytes were preserved and were not revalidated as a current result."
            } else if legacy {
                "Historical verification evidence uses a legacy schema and is not revalidated as a current result."
            } else if archived_revalidation.is_some() {
                "The archived Contract was reviewed and amended; historical evidence is preserved while a successor revalidates the current Contract."
            } else {
                "Historical verification evidence was produced by an older Runtime and is not revalidated as a current result."
            },
            Some(if retirement_state.is_some() {
                "retired_or_replaced"
            } else if legacy {
                "legacy_evidence_historical"
            } else if archived_revalidation.is_some() {
                "contract_amendment_revalidation_pending"
            } else {
                "historical_evidence_not_revalidated"
            }),
        )
    } else {
        match evidence_state.expect("non-legacy evidence state exists") {
            EvidenceState::Complete => (
                OutcomeState::Verified,
                DecisionState::Green,
                "Verification evidence is valid; user-visible benefit remains explicitly unknown.",
                None,
            ),
            EvidenceState::Missing => (
                OutcomeState::NotReady,
                DecisionState::Yellow,
                "No verification evidence is present; outcome is not ready.",
                Some("verification_evidence_missing"),
            ),
            EvidenceState::Stale => (
                OutcomeState::NotReady,
                DecisionState::Yellow,
                "Verification evidence is stale for the current repository snapshot; outcome is not ready.",
                Some("evidence_stale"),
            ),
            EvidenceState::Contradictory => (
                OutcomeState::Unknown,
                DecisionState::Red,
                "Verification evidence is contradictory or identity-bound to another context; outcome is stopped.",
                Some("evidence_contradictory"),
            ),
            EvidenceState::Unknown => (
                OutcomeState::Unknown,
                DecisionState::Red,
                "Verification evidence could not be validated; outcome is stopped.",
                Some("evidence_unknown"),
            ),
        }
    };
    let (recovery_decision, recovery_decision_invalid) =
        match load_recovery_decision(&root, work_item_id, current_runtime) {
            Ok(decision) => (decision, false),
            Err(_) => (None, true),
        };
    let mut frozen_archived_task_report: Option<TaskOutcomeReport> = None;
    let mut frozen_probe_summary = None;
    let mut captured_finish_usage = None;
    let mut frozen_archived_summary: Option<serde_json::Value> = None;
    let mut frozen_archive_manifest: Option<(serde_json::Value, bool)> = None;
    if archived {
        let archive_manifest = archive.join(format!("{work_item_id}.archive.json"));
        let manifest = read_json(&archive_manifest).ok();
        let manifest_requires_report = manifest.as_ref().is_some_and(|manifest| {
            !manifest["files"]["taskReportDigest"].is_null()
                || !manifest["files"]["taskReportMarkdownDigest"].is_null()
        });
        let report_required = manifest_requires_report
            || registered_worktree_evidence::read_registered_worktree_file_bounded(
                &root,
                &format!(".ai/work-items/archive/{work_item_id}.summary.json"),
                MAX_EXTERNAL_EVIDENCE_BYTES,
            )
            .ok()
            .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
            .is_some_and(|summary| {
                !summary["taskOutcomeProjectionPolicy"].is_null()
                    || !summary["lifecycleFacts"]["taskOutcomeProjectionFinishBinding"].is_null()
            });
        if report_required {
            let verified_archive = manifest.as_ref().map(|manifest| {
                verify_archive_manifest_with_report_options_and_hook(
                    &root,
                    work_item_id,
                    manifest,
                    None,
                    after_outer_digest_checks,
                )
                .or_else(|_| {
                    recovery_decision
                        .as_ref()
                        .filter(|decision| {
                            decision.decision == "supersede"
                                && decision.predecessor_archive_manifest_digest.is_some()
                        })
                        .ok_or_else(|| ObserverError::State {
                            path: archive_manifest.clone(),
                            message: "historical supersede recovery is unavailable".into(),
                        })
                        .and_then(|decision| {
                            verify_historical_supersede_manifest_with_report(
                                &root,
                                work_item_id,
                                manifest,
                                decision,
                            )
                        })
                })
            });
            let verified_archive = verified_archive.and_then(Result::ok);
            if verified_archive
                .as_ref()
                .is_none_or(|verified| verified.task_outcome_report.is_none())
            {
                state = OutcomeState::Unknown;
                decision_state = DecisionState::Red;
                summary = "Archived Task Outcome evidence is malformed or not bound to the archive manifest; outcome is stopped.";
                evidence_unknown = Some("outcome_report_invalid");
            } else {
                let verified = verified_archive.expect("verified archive result was checked above");
                if verified.markdown_digest_mismatch.is_none() {
                    frozen_probe_summary = frozen_finish_probe_summary(&verified);
                    captured_finish_usage = verified.finish_bound_usage;
                }
                frozen_archived_summary = Some(verified.archived_summary);
                frozen_archive_manifest = Some((verified.archive_manifest, true));
                frozen_archived_task_report = verified.task_outcome_report;
            }
        } else {
            frozen_archive_manifest = manifest.map(|manifest| (manifest, false));
        }
    }
    let finalization_pending = archived
        && !historical
        && effective_resource_context.is_some()
        && verify_resource_finalization_internal(&root, work_item_id, current_runtime).is_err();
    if finalization_pending && state == OutcomeState::Verified {
        decision_state = DecisionState::Yellow;
        summary = "Archived verification is valid, but provider finalization evidence is missing or invalid; cleanup remains pending.";
        evidence_unknown = Some("resource_finalization_pending");
    }
    let close_decision_path = root
        .join(".ai/decisions")
        .join(format!("{work_item_id}.close.json"));
    let closed_usage_validation = usage::validate_frozen_usage_and_report_with_verified_finish(
        &root,
        work_item_id,
        captured_finish_usage,
    );
    let frozen_closed_task_report = if archived
        && closed_usage_validation.is_ok()
        && close_decision_is_valid_for_status(&root, work_item_id, &contract.repository_id)
    {
        validated_close_task_report(&closed_usage_validation)
    } else {
        None
    };
    let frozen_usage_invalid = archived && closed_usage_validation.is_err();
    let close_pending = archived
        && (frozen_usage_invalid
            || (!historical
                && !close_decision_is_valid_for_status(
                    &root,
                    work_item_id,
                    &contract.repository_id,
                )));
    if close_pending
        && decision_state != DecisionState::Red
        && (state == OutcomeState::Verified || frozen_usage_invalid)
    {
        decision_state = DecisionState::Yellow;
        summary = if frozen_usage_invalid {
            "Archived evidence is preserved, but the frozen close usage report is invalid; terminal handoff remains blocked."
        } else {
            "Archived verification is valid, but the required human close decision is missing or invalid; authorization remains pending."
        };
        evidence_unknown = Some(if frozen_usage_invalid {
            "frozen_usage_invalid"
        } else if fs::symlink_metadata(&close_decision_path).is_ok() {
            "close_decision_invalid"
        } else {
            "close_decision_pending"
        });
    }
    let current_summary_path = active.join(format!("{work_item_id}.summary.json"));
    let current_summary = read_json(&current_summary_path).ok();
    let continuity_managed = current_summary.as_ref().is_some_and(|summary| {
        !summary["activationContinuity"].is_null() || !summary["activationRecovery"].is_null()
    }) || ["activation-transition", "activation-recovery"].iter().any(
        |suffix| {
            fs::symlink_metadata(root.join(format!(".ai/evidence/{work_item_id}.{suffix}"))).is_ok()
        },
    );
    if !archived && continuity_managed {
        let history = contract_amendment::read_work_item_contract_amendments(&root, work_item_id)?;
        let digest = contract_digest(&contract_path)?;
        contract_amendment::validate_transition_chain(
            &root,
            work_item_id,
            &history,
            Some(&digest),
        )?;
    }
    if recovery_decision_invalid {
        state = OutcomeState::Unknown;
        decision_state = DecisionState::Red;
        summary = "Recovery decision evidence is malformed, foreign, stale, or not bound to the current predecessor; outcome is stopped.";
        evidence_unknown = Some(RECOVERY_DECISION_INVALID);
    }
    let historical_status = if historical {
        Some(if let Some(state) = retirement_state.as_deref() {
            state.to_owned()
        } else if legacy {
            "legacy".to_owned()
        } else if archived_revalidation.is_some() {
            "contract_amendment_revalidation".to_owned()
        } else {
            "runtime_historical".to_owned()
        })
    } else {
        recovery_decision
            .as_ref()
            .filter(|decision| decision.decision == "supersede")
            .map(|_| "superseded".to_owned())
    };
    if historical_status.as_deref() == Some("superseded") {
        state = OutcomeState::Unknown;
        decision_state = DecisionState::Yellow;
        summary = "This Work Item was superseded as historical evidence; its original bytes were preserved and were not revalidated as a current result.";
        evidence_unknown = Some("historical_evidence_not_current");
    }
    let attempt_advisory = current_verification_attempt_projection(
        &root,
        work_item_id,
        &contract_path,
        snapshot,
        current_runtime,
        provided_snapshot_digest,
        !archived && evidence_unknown == Some("verification_evidence_missing"),
    )?;
    let mut unknowns = vec!["user_visible_benefit_not_declared".into()];
    let (current_attempt, latest_failed_attempt) = match attempt_advisory {
        lifecycle::VerificationAttemptAdvisory::Observed(attempts) => {
            attempts.map_or((None, None), |attempts| *attempts)
        }
        lifecycle::VerificationAttemptAdvisory::Unavailable => {
            unknowns.push(lifecycle::VERIFICATION_ATTEMPT_ADVISORY_UNAVAILABLE.into());
            (None, None)
        }
    };
    if !archived
        && decision_state != DecisionState::Green
        && has_unconfirmed_finish_diagnostic(&root, work_item_id, &contract.repository_id)
    {
        unknowns.push("prior_finish_diagnostic_unconfirmed".into());
    }
    if decision_state == DecisionState::Green
        && read_json(&root.join(&evidence_ref))
            .ok()
            .is_some_and(|evidence| {
                evidence["receipt"]["executionRecords"]
                    .as_array()
                    .is_some_and(|records| {
                        records.iter().any(|record| {
                            record["unmanagedDescendantsUnproved"].as_bool() == Some(true)
                        })
                    })
            })
    {
        summary = "Verification passed for WI-managed processes; unregistered escaped descendants were not proved to exit.";
        unknowns.push("unmanaged_descendant_closure_unproved".into());
    }
    if let Some(code) = evidence_unknown {
        unknowns.push(code.into());
    }
    if frozen_usage_invalid {
        unknowns.push("frozen_usage_invalid".into());
    }
    if let Some(attempt) = current_attempt.as_ref()
        && attempt.state == "formal_receipt_rejected"
    {
        let code = attempt.diagnostic_code.as_deref().unwrap_or("unknown");
        let message = attempt
            .diagnostic_message
            .as_deref()
            .unwrap_or("diagnostic unavailable");
        unknowns.push(format!(
            "verification_attempt_formal_receipt_rejected:{}:{}:{}:snapshot={}:evidence={}",
            attempt.attempt_id, code, message, attempt.snapshot_digest, attempt.path
        ));
    }
    if let Some(attempt) = latest_failed_attempt.as_ref() {
        unknowns.push(format!(
            "verification_attempt_execution_failed:{}:snapshot={}:evidence={}",
            attempt.attempt_id, attempt.snapshot_digest, attempt.path
        ));
    }
    if let Some(attempt) = current_attempt.as_ref()
        && attempt.state == "cleanup_unknown"
    {
        unknowns.push(format!(
            "verification_attempt_cleanup_unknown:{}:{}:snapshot={}:evidence={}",
            attempt.command_result.as_deref().unwrap_or("unknown"),
            attempt.attempt_id,
            attempt.snapshot_digest,
            attempt.path
        ));
    }
    if contract.acceptance_criteria.is_empty() {
        unknowns.push("acceptanceCriteria".into());
    }
    unknowns.sort();
    unknowns.dedup();
    let mut outcome_evidence_refs = vec![evidence_ref.clone()];
    if let Some(attempt) = current_attempt.as_ref() {
        outcome_evidence_refs.push(attempt.path.clone());
    }
    if let Some(attempt) = latest_failed_attempt {
        outcome_evidence_refs.push(attempt.path);
    }
    let report = HumanBenefitReport {
        state: OutcomeState::Unknown,
        user_visible_changes: Vec::new(),
        affected_users: Vec::new(),
        unknowns: vec!["user_visible_benefit_not_declared".into()],
        evidence_refs: outcome_evidence_refs.clone(),
    };
    let summary_path = contract_path
        .parent()
        .map(|parent| parent.join(format!("{work_item_id}.summary.json")));
    let summary_value = if archived {
        frozen_archived_summary.or_else(|| {
            summary_path
                .as_deref()
                .and_then(|path| read_json(path).ok())
        })
    } else {
        summary_path
            .as_deref()
            .and_then(|path| read_json(path).ok())
    };
    if let Some(summary) = summary_value.as_ref()
        && let Some(ledger) = summary.get("processCleanup")
    {
        match ledger.get("entries").and_then(serde_json::Value::as_array) {
            Some(entries)
                if entries
                    .iter()
                    .any(|entry| entry["state"] != "direct_child_reaped") =>
            {
                unknowns.push("wi_process_cleanup_unresolved".into());
            }
            None => unknowns.push("wi_process_cleanup_record_invalid".into()),
            _ => {}
        }
        unknowns.sort();
        unknowns.dedup();
    }
    if summary_value.as_ref().is_some_and(|summary| {
        summary["activationRecovery"]["historicalTransitionAuthentication"] == "unknown"
    }) {
        unknowns.push("historical_transition_authentication_unknown".into());
        unknowns.sort();
        unknowns.dedup();
    }
    let linked_diagnostic = if !archived
        && historical_status.is_none()
        && summary_value.as_ref().is_some_and(|summary| {
            summary["state"] == "checkpointed"
                && summary["failedGate"] == "finish.linked_project_declaration"
        }) {
        active_finish_diagnostic(&root, work_item_id, &contract.repository_id).filter(|record| {
            if record["failedGate"] != "finish.linked_project_declaration" {
                return false;
            }
            let source = provided_snapshot_digest
                .cloned()
                .or_else(|| snapshot_digest(snapshot).ok());
            let current = source.and_then(|digest| {
                crate::project_governance::linked_submission_binding(&root, &contract_path, &digest)
                    .ok()
            });
            let recorded = serde_json::from_value::<
                crate::project_governance::LinkedSubmissionBinding,
            >(record["linkedSubmissionBinding"].clone())
            .ok();
            current.is_some() && current == recorded
        })
    } else {
        None
    };
    let linked_condition = linked_diagnostic
        .as_ref()
        .and_then(|record| record["recoveryCondition"].as_str());
    if linked_condition.is_some() {
        state = OutcomeState::Unknown;
        decision_state = DecisionState::Red;
        summary =
            "Declared verification passed, but finish is blocked by a stale project declaration.";
        unknowns.push("linked_project_declaration_stale".into());
        unknowns.sort();
        unknowns.dedup();
    }
    let current_task_report = task_outcome_report(TaskOutcomeReportInput {
        root: &root,
        contract_path: &contract_path,
        contract: &contract,
        summary: summary_value.as_ref(),
        snapshot_digest: provided_snapshot_digest
            .cloned()
            .or_else(|| snapshot_digest(snapshot).ok()),
        state: state.clone(),
        decision_state: decision_state.clone(),
        summary_text: summary,
        unknowns: &unknowns,
        evidence_ref: &evidence_ref,
        failed_gate_override: linked_condition.map(|_| "finish.linked_project_declaration"),
        recovery_condition_override: linked_condition,
        historical,
        usage_cutoff: None,
        closed_usage_validation: Some(&closed_usage_validation),
    })?;
    let mut task_report = if frozen_usage_invalid {
        current_task_report
    } else {
        frozen_closed_task_report
            .or(frozen_archived_task_report)
            .unwrap_or(current_task_report)
    };
    if archived && let Some((manifest, verified)) = frozen_archive_manifest.as_ref() {
        resolve_archived_task_report_references(
            &root,
            work_item_id,
            manifest,
            !*verified,
            &mut task_report,
        )?;
    }
    let failed_gate = task_report.failed_gate.clone();
    let recovery_condition = task_report.recovery_condition.clone();
    let probe_summary = if !archived && !historical {
        summary_value.as_ref().and_then(|summary| {
            current_finish_probe_summary(&root, &contract_path, &contract, summary, || {
                provided_snapshot_digest
                    .cloned()
                    .or_else(|| snapshot_digest(snapshot).ok())
            })
        })
    } else {
        frozen_probe_summary
    };
    let worldline_effect = crate::worldline_offline::observe_effect_projection(
        &root,
        &contract,
        &contract_digest(&contract_path)?,
        snapshot.head.as_deref().unwrap_or(""),
    );
    Ok(OutcomeV2 {
        schema_version: 2,
        source_coverage: None,
        worldline_effect,
        probe_summary,
        repository_id: contract.repository_id,
        work_item_id: work_item_id.into(),
        state,
        decision_state: Some(decision_state),
        summary: summary.into(),
        acceptance_results: contract.acceptance_criteria,
        unknowns,
        evidence_refs: outcome_evidence_refs,
        human_benefit_report: report,
        task_outcome_report: Some(task_report),
        failed_gate,
        recovery_condition,
        recovery_decision,
        historical_status,
        governance_reasons: Vec::new(),
        finalization: None,
    })
}
