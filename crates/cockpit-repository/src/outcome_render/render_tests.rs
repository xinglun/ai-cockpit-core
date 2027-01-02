use super::{
    FinalizationProjection, HumanDecisionProjection, ObservationLedger, OutcomeRenderInput,
    assemble_outcome_render_input_with_hook, finalization_action_projection,
    finalization_action_projection_for_context, register_json_path_references,
    render_human_outcome,
};
use crate::{
    WorkItemStartOptions, attach, checkpoint_work_item, preflight_work_item, record_verification,
    start_work_item_with_options,
};
use cockpit_core::{DecisionState, Digest};
use cockpit_protocol::{
    FinalizationActionId, FinalizationActionProjection, FinalizationAuthorization,
    FinalizationObservationState, FinalizationSafety, HumanBenefitReport, HumanDecision,
    OutcomeFinalizationCleanupProjection, OutcomeFinalizationResource,
    OutcomeFinalizationResourceDisposition, OutcomeState, OutcomeV2, RuntimeContext,
};
use std::{fs, path::Path, process::Command};

#[test]
fn finish_usage_reference_preserves_mixed_measured_and_estimated_totals() {
    let mut mixed = cockpit_protocol::UsageSummary::unknown(
        "WI-RENDER-TEST",
        "2026-12-09T00:00:00Z".into(),
        "frozen_usage_invalid",
    );
    assert_eq!(
        super::human_finish_usage_reference(Some(&mixed), "en"),
        ["Token usage: unavailable (frozen usage evidence is invalid)"],
    );
    mixed.totals.input_tokens = Some(1200);
    mixed.totals.output_tokens = Some(5);
    mixed
        .agent_estimates
        .push(cockpit_protocol::UsageTokenCounts {
            input_tokens: Some(7),
            ..Default::default()
        });
    assert_eq!(
        super::human_finish_usage_reference(Some(&mixed), "en"),
        [
            "Approximate tokens at finish: input 1.2k, output 5",
            "Approximate tokens (separate agent estimate): input 7",
        ],
    );
    mixed.totals = cockpit_protocol::UsageTokenCounts::default();
    assert_eq!(
        super::human_finish_usage_reference(Some(&mixed), "en"),
        ["Approximate tokens (separate agent estimate): input 7"],
    );
}

fn base_outcome() -> OutcomeV2 {
    OutcomeV2 {
        schema_version: 2,
        source_coverage: None,
        probe_summary: None,
        repository_id: "sha256:aaaa".into(),
        work_item_id: "WI-RENDER-TEST".into(),
        state: OutcomeState::Verified,
        decision_state: Some(DecisionState::Green),
        summary: "verified".into(),
        acceptance_results: vec![],
        unknowns: vec![],
        evidence_refs: vec![".ai/evidence/WI-RENDER-TEST.verification.json".into()],
        human_benefit_report: HumanBenefitReport {
            state: OutcomeState::Verified,
            user_visible_changes: vec![],
            affected_users: vec![],
            unknowns: vec![],
            evidence_refs: vec![],
        },
        task_outcome_report: None,
        failed_gate: None,
        recovery_condition: None,
        recovery_decision: None,
        historical_status: None,
        governance_reasons: Vec::new(),
        finalization: None,
    }
}

#[test]
fn json_scope_globs_are_not_treated_as_file_references() {
    let root = tempfile::tempdir().expect("tempdir");
    fs::create_dir_all(root.path().join(".ai/evidence")).expect("create evidence directory");
    fs::write(root.path().join(".ai/evidence/proof.json"), b"proof bytes")
        .expect("write referenced evidence");

    let source = root.path().join(".ai/work-items/active/WI-A.contract.json");
    let value = serde_json::json!({
        "scope": [".ai/**"],
        "evidenceRefs": [".ai/evidence/proof.json"]
    });
    let mut ledger = ObservationLedger::new(root.path());
    register_json_path_references(&mut ledger, root.path(), &value, &source)
        .expect("register concrete file references without treating scope globs as paths");

    assert_eq!(
        ledger
            .cached_file_bytes(&root.path().join(".ai/evidence/proof.json"))
            .expect("concrete evidence reference was registered"),
        Some(b"proof bytes".as_slice())
    );
    assert!(
        ledger
            .cached_file_bytes(&root.path().join(".ai/**"))
            .is_err(),
        "a scope glob must not be registered as a repository file dependency"
    );
}

fn input(human_decision: HumanDecisionProjection, archived_unclosed: bool) -> OutcomeRenderInput {
    OutcomeRenderInput {
        outcome: base_outcome(),
        delivery_continuity: None,
        legacy_outcome: None,
        human_decision,
        archived_unclosed,
        lifecycle_status: "implementation_active".into(),
        finalization: FinalizationProjection {
            state: "not_observed".into(),
            error_code: None,
            disposition: None,
            action: "use_current_runtime_observation".into(),
            reliable: false,
            observation_state: Some(FinalizationObservationState::NotObserved),
            error: None,
            next_action: Some(finalization_action_projection(
                "use_current_runtime_observation",
            )),
            cleanup: None,
        },
        reason_keys: Vec::new(),
        assembly: None,
    }
}

#[test]
fn probe_summary_adds_only_recorded_evidence_to_all_human_views() {
    use cockpit_protocol::probe_outcome::{
        ProbeOutcomeBinding, ProbeOutcomeEvidence, ProbeOutcomeFacts, project_probe_outcome,
    };
    let no_facts = input(HumanDecisionProjection::Missing, false);
    let binding = ProbeOutcomeBinding {
        repository_id: no_facts.outcome.repository_id.clone(),
        work_item_id: no_facts.outcome.work_item_id.clone(),
        contract_digest: Digest::sha256_bytes(b"contract"),
        source_snapshot_digest: Digest::sha256_bytes(b"candidate"),
        declaration_policy_digest: Digest::sha256_bytes(b"policy"),
    };
    let facts = ProbeOutcomeFacts {
        binding: binding.clone(),
        observed: vec![ProbeOutcomeEvidence {
            probe_id: "documentation-scope".into(),
            evidence_ref: ".ai/evidence/WI-RENDER-TEST/receipt.json".into(),
            evidence_digest: Digest::sha256_bytes(b"recorded evidence"),
        }],
        updated: vec![],
        remaining: vec![],
    };
    let mut with_facts = no_facts.clone();
    with_facts.outcome.probe_summary = project_probe_outcome(&binding, &facts).map(Box::new);
    for view in [
        super::OutcomeRenderView::Summary,
        super::OutcomeRenderView::Full,
    ] {
        for (language, advisory) in [
            (
                "en",
                "Probe evidence: 1 observed, 0 recorded updates, 0 recorded remaining.",
            ),
            (
                "zh-CN",
                "检查记录：发现 1 项，记录更新 0 项，记录仍有问题 0 项。",
            ),
            (
                "ja",
                "確認記録: 検出 1 件、更新の記録 0 件、残件の記録 0 件。",
            ),
        ] {
            let ordinary = super::render_human_outcome_with_view(&no_facts, language, view);
            assert_eq!(
                super::render_human_outcome_with_view(&with_facts, language, view),
                format!("{ordinary}\n\n{advisory}")
            );
            assert!(!ordinary.contains(advisory));
        }
    }
    let machine = serde_json::to_value(&with_facts.outcome).unwrap();
    assert_eq!(
        machine["probeSummary"]["observed"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let ordinary = serde_json::to_value(&no_facts.outcome).unwrap();
    assert_eq!(machine["decisionState"], ordinary["decisionState"]);
    assert!(ordinary.get("probeSummary").is_none());
}

fn decision() -> HumanDecision {
    HumanDecision {
        decision: "approved".into(),
        actor: "human:owner".into(),
        authority_source: "explicit-test".into(),
        reason: "reviewed the evidence".into(),
        evidence_refs: vec![],
        policy_refs: vec![],
        decided_at: "2026-09-08T00:00:00Z".into(),
        resume_condition: None,
    }
}

fn observed_repository() -> tempfile::TempDir {
    let directory = tempfile::tempdir().expect("tempdir");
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
                "user.name=Outcome Fixture",
                "-c",
                "user.email=outcome-fixture@example.invalid",
                "-c",
                "core.hooksPath=.git/no-fixture-hooks",
                "commit",
                "--allow-empty",
                "--no-gpg-sign",
                "-qm",
                "Outcome fixture baseline",
            ])
            .env("GIT_AUTHOR_DATE", "2000-01-01T00:00:00Z")
            .env("GIT_COMMITTER_DATE", "2000-01-01T00:00:00Z")
            .current_dir(directory.path())
            .status()
            .expect("create synthetic baseline")
            .success()
    );
    attach(directory.path()).expect("attach");
    let id = "WI-OBSERVATION-BOUNDARY";
    start_work_item_with_options(
        directory.path(),
        id,
        "test observation-bound Outcome assembly",
        "detect deterministic lifecycle fact changes",
        &["src/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            ..Default::default()
        },
    )
    .expect("start");
    let contract = directory
        .path()
        .join(format!(".ai/work-items/active/{id}.contract.json"));
    let preflight = preflight_work_item(directory.path(), &contract).expect("preflight");
    assert_ne!(preflight.state, DecisionState::Red, "{preflight:?}");
    checkpoint_work_item(directory.path(), id).expect("checkpoint");
    record_verification(
        directory.path(),
        id,
        &serde_json::json!({"passed": true}),
        "0.2.89",
        &Digest::sha256_bytes(b"test-runtime"),
    )
    .expect("verification");
    directory
}

#[test]
fn outcome_assembly_retries_once_after_deterministic_record_change() {
    let directory = observed_repository();
    let id = "WI-OBSERVATION-BOUNDARY";
    let summary = directory
        .path()
        .join(format!(".ai/work-items/active/{id}.summary.json"));
    let mut hook = |attempt| {
        if attempt == 1 {
            fs::write(
                &summary,
                serde_json::to_vec_pretty(&serde_json::json!({
                    "state": "checkpointed",
                    "deterministicMutation": true
                }))
                .expect("summary JSON"),
            )
            .expect("mutate summary");
        }
    };
    let input =
        assemble_outcome_render_input_with_hook(directory.path(), id, None, Some(&mut hook))
            .expect("bounded retry succeeds on stable second observation");
    assert_eq!(input.assembly.expect("assembly metadata").attempts, 2);
    assert_eq!(input.outcome.finalization, Some(input.finalization.clone()));
    assert_eq!(input.outcome.governance_reasons, input.reason_keys);
}

#[cfg(unix)]
#[test]
fn outcome_assembly_rejects_a_symlinked_active_contract() {
    use std::os::unix::fs::symlink;

    let directory = observed_repository();
    let id = "WI-OBSERVATION-BOUNDARY";
    let contract = directory
        .path()
        .join(format!(".ai/work-items/active/{id}.contract.json"));
    let target = directory
        .path()
        .join(format!(".ai/work-items/active/{id}.contract.target.json"));
    fs::rename(&contract, &target).expect("move contract target");
    symlink(&target, &contract).expect("symlink contract");

    let error = super::assemble_outcome_render_input_with_hook(directory.path(), id, None, None)
        .expect_err("active Contract symlink must fail closed");
    assert!(error.to_string().contains("regular non-symlink"), "{error}");
}

#[test]
fn resource_facts_are_read_once_and_reused_by_boundary_digests() {
    let mut git_queries = 0;
    let external = super::resource_observation_facts_with(|args| {
        git_queries += 1;
        Some(if args[0] == "branch" {
            "main".into()
        } else {
            "worktree".into()
        })
    });
    assert_eq!(git_queries, 2, "one branch and one worktree query");
    let ledger = ObservationLedger::new(Path::new("/tmp/request-local-ledger"));
    let first = ledger.digest(&external);
    let second = ledger.digest(&external);
    assert_eq!(first, second);
    assert_eq!(
        git_queries, 2,
        "digest consumers must not re-query Git facts"
    );
}

#[test]
fn outcome_assembly_registers_event_stream_drift() {
    let directory = observed_repository();
    let id = "WI-OBSERVATION-BOUNDARY";
    let events = directory
        .path()
        .join(format!(".ai/work-items/active/{id}.events.jsonl"));
    let mut hook = |attempt| {
        if attempt == 1 {
            fs::write(&events, b"observation mutation\n").expect("mutate event stream");
        }
    };
    let input =
        assemble_outcome_render_input_with_hook(directory.path(), id, None, Some(&mut hook))
            .expect("bounded retry succeeds after event drift");
    assert_eq!(input.assembly.expect("assembly metadata").attempts, 2);
}

#[test]
fn outcome_assembly_stops_after_bounded_record_changes() {
    let directory = observed_repository();
    let id = "WI-OBSERVATION-BOUNDARY";
    let summary = directory
        .path()
        .join(format!(".ai/work-items/active/{id}.summary.json"));
    let mut hook = |attempt| {
        fs::write(
            &summary,
            serde_json::to_vec_pretty(&serde_json::json!({
                "state": "checkpointed",
                "deterministicMutation": attempt
            }))
            .expect("summary JSON"),
        )
        .expect("mutate summary");
    };
    let error =
        assemble_outcome_render_input_with_hook(directory.path(), id, None, Some(&mut hook))
            .expect_err("continuous mutation must fail closed");
    assert!(error.to_string().contains("bounded assembly"));
    assert!(error.to_string().contains("result is unknown"));
}

#[test]
fn timezone_handoff_rejects_lifecycle_drift_between_guard_and_audit_read() {
    let directory = observed_repository();
    let id = "WI-OBSERVATION-BOUNDARY";
    let input = assemble_outcome_render_input_with_hook(directory.path(), id, None, None)
        .expect("guarded Outcome assembly");
    let summary = directory
        .path()
        .join(format!(".ai/work-items/active/{id}.summary.json"));
    let mut drift = || {
        let mut changed: serde_json::Value =
            serde_json::from_slice(&fs::read(&summary).expect("summary")).expect("JSON");
        changed["lifecycleFacts"]["close"] = serde_json::json!({
            "eventType":"work_item_closed",
            "occurredAt":"2026-10-07T08:00:00Z",
            "recordedAt":"2026-10-07T08:00:00Z",
            "actorProvenance":"unknown"
        });
        fs::write(&summary, serde_json::to_vec_pretty(&changed).expect("JSON"))
            .expect("lifecycle drift");
    };
    let runtime = RuntimeContext {
        runtime_version: "1.0.1-test".into(),
        protocol_version: cockpit_protocol::PROTOCOL_VERSION,
        runtime_digest: Digest::sha256_bytes(b"timezone-drift-test"),
    };
    let error = super::render_human_outcome_with_timezone_with_hook(
        directory.path(),
        &input,
        &runtime,
        "en",
        super::OutcomeRenderView::Summary,
        "Asia/Tokyo",
        Some(&mut drift),
    )
    .expect_err("a timezone line must not mix lifecycle generations");
    assert!(error.to_string().contains("changed"), "{error}");
}

#[test]
fn renderer_is_driven_by_in_memory_facts_for_missing_decision() {
    let text = render_human_outcome(&input(HumanDecisionProjection::Missing, false), "en");
    assert!(text.contains("Human decisions\n- Not recorded"), "{text}");
}

#[test]
fn renderer_preserves_valid_decision_and_assurance() {
    let text = render_human_outcome(
        &input(
            HumanDecisionProjection::Valid {
                decision: decision(),
                assurance: Some("repository_verified".into()),
            },
            false,
        ),
        "en",
    );
    assert!(text.contains("Decision: approved"), "{text}");
    assert!(text.contains("Actor: human:owner"), "{text}");
    assert!(
        text.contains("Assurance level: repository_verified"),
        "{text}"
    );
}

#[test]
fn invalid_decision_is_visible_as_unknown() {
    let text = render_human_outcome(
        &input(
            HumanDecisionProjection::Invalid("decision record is not closed"),
            false,
        ),
        "en",
    );
    assert!(
        text.contains("Unknown: structured human decision record is invalid"),
        "{text}"
    );
    assert!(text.contains("decision record is not closed"), "{text}");
}

#[test]
fn archived_unclosed_recommends_close_decision() {
    let input = input(HumanDecisionProjection::Missing, true);
    for (language, human_review, unrelated_progress) in [
        (
            "en",
            "Ask an authorized person to review the archive and decide whether to close this Work Item",
            "Unrelated work can continue.",
        ),
        (
            "ja",
            "担当者がアーカイブの証跡を確認し、この WI のクローズを判断",
            "無関係な WI は継続できます。",
        ),
        (
            "zh",
            "请真人审阅归档证据并明确决定是否关闭这个 WI",
            "无关 WI 可继续。",
        ),
    ] {
        for view in [
            super::OutcomeRenderView::Full,
            super::OutcomeRenderView::Summary,
        ] {
            let text = super::render_human_outcome_with_view(&input, language, view);
            assert!(text.contains(human_review), "{language}: {text}");
            assert!(text.contains(unrelated_progress), "{language}: {text}");
        }
    }
}

#[test]
fn finalization_recovery_actions_follow_classified_facts() {
    let mut missing = input(HumanDecisionProjection::Missing, true);
    missing.finalization.state = "receipt_missing".into();
    missing.finalization.action = "inspect_resources_and_record_receipt".into();
    missing.finalization.observation_state = Some(FinalizationObservationState::ReceiptMissing);
    missing.finalization.next_action = Some(finalization_action_projection(
        "inspect_resources_and_record_receipt",
    ));
    let missing_text = render_human_outcome(&missing, "en");
    let missing_summary =
        super::render_human_outcome_with_view(&missing, "en", super::OutcomeRenderView::Summary);
    assert!(missing_text.contains("Re-observe"), "{missing_text}");
    assert!(missing_summary.contains("Re-observe"), "{missing_summary}");
    assert!(!missing_text.contains("delete the exact"), "{missing_text}");
    assert!(
        !missing_summary.contains("delete the exact"),
        "{missing_summary}"
    );

    let mut retained = input(HumanDecisionProjection::Missing, true);
    retained.finalization.state = "verified".into();
    retained.finalization.disposition = Some("retained".into());
    retained.finalization.observation_state = Some(FinalizationObservationState::VerifiedRetained);
    retained.finalization.next_action = Some(finalization_action_projection(
        "retain_resources_and_follow_close_rules",
    ));
    let retained_text = render_human_outcome(&retained, "en");
    let retained_summary =
        super::render_human_outcome_with_view(&retained, "en", super::OutcomeRenderView::Summary);
    assert!(retained_text.contains("do not delete"), "{retained_text}");
    assert!(
        retained_text.contains("retained by plan"),
        "{retained_text}"
    );
    assert!(
        retained_summary.contains("do not delete"),
        "{retained_summary}"
    );
    assert!(
        retained_summary.contains("retained by plan"),
        "{retained_summary}"
    );

    let mut deleted = input(HumanDecisionProjection::Missing, true);
    deleted.finalization.state = "verified".into();
    deleted.finalization.disposition = Some("deleted".into());
    deleted.finalization.observation_state = Some(FinalizationObservationState::VerifiedDeleted);
    deleted.finalization.next_action = Some(finalization_action_projection(
        "record_close_decision_if_required",
    ));
    let deleted_text = render_human_outcome(&deleted, "en");
    let deleted_summary =
        super::render_human_outcome_with_view(&deleted, "en", super::OutcomeRenderView::Summary);
    assert!(
        deleted_text.contains("required human close decision"),
        "{deleted_text}"
    );
    assert!(
        deleted_summary.contains("required human close decision"),
        "{deleted_summary}"
    );
    assert!(!deleted_text.contains("delete the exact"), "{deleted_text}");
    assert!(
        !deleted_summary.contains("delete the exact"),
        "{deleted_summary}"
    );

    for (state, action, marker) in [
        (
            "identity_mismatch",
            "inspect_binding_and_recovery_evidence",
            "identity mismatches",
        ),
        (
            "record_corrupt",
            "inspect_binding_and_recovery_evidence",
            "corrupt or invalid",
        ),
    ] {
        let mut classified = input(HumanDecisionProjection::Missing, true);
        classified.finalization.state = state.into();
        classified.finalization.action = action.into();
        classified.finalization.observation_state = Some(match state {
            "identity_mismatch" => FinalizationObservationState::IdentityMismatch,
            _ => FinalizationObservationState::RecordCorrupt,
        });
        classified.finalization.next_action = Some(finalization_action_projection(action));
        for language in ["en", "zh", "ja"] {
            let summary = super::render_human_outcome_with_view(
                &classified,
                language,
                super::OutcomeRenderView::Summary,
            );
            let full = super::render_human_outcome_with_view(
                &classified,
                language,
                super::OutcomeRenderView::Full,
            );
            assert!(
                summary.contains(marker) || language != "en",
                "{language}: {summary}"
            );
            assert!(
                full.contains(marker) || language != "en",
                "{language}: {full}"
            );
            assert!(
                summary.contains("inspect")
                    || summary.contains("Inspect")
                    || summary.contains("Check")
                    || summary.contains("检查")
                    || summary.contains("核对")
                    || summary.contains("確認"),
                "{language}: {summary}"
            );
            assert!(
                full.contains("inspect")
                    || full.contains("Inspect")
                    || full.contains("Check")
                    || full.contains("检查")
                    || full.contains("核对")
                    || full.contains("確認"),
                "{language}: {full}"
            );
        }
    }
}

#[test]
fn receipt_next_action_is_executable_and_retained_action_is_non_destructive() {
    let receipt = finalization_action_projection_for_context(
        "record_finalization_receipt",
        Path::new("/repo"),
        "WI-42",
    );
    let receipt_args = receipt.argv.as_ref().expect("receipt command");
    let expected_receipt_prefix = vec![
        "ai-cockpit",
        "work-item",
        "finalize",
        "--repo",
        "/repo",
        "--id",
        "WI-42",
        "--input",
    ];
    let expected_receipt_path = Path::new("/repo")
        .join(".ai")
        .join("decisions")
        .join("WI-42.finalize.json");
    assert_eq!(receipt_args.len(), expected_receipt_prefix.len() + 1);
    assert_eq!(
        &receipt_args[..expected_receipt_prefix.len()],
        expected_receipt_prefix
    );
    assert_eq!(
        Path::new(receipt_args.last().expect("receipt input path")),
        expected_receipt_path.as_path()
    );
    let retained = finalization_action_projection_for_context(
        "retain_resources_and_follow_close_rules",
        Path::new("/repo"),
        "WI-42",
    );
    assert_eq!(
        retained.id,
        FinalizationActionId::PreserveHistoricalEvidence
    );
    assert_eq!(
        retained.safety,
        cockpit_protocol::FinalizationSafety::StopAndPreserveEvidence
    );
    assert_eq!(
        retained.authorization,
        cockpit_protocol::FinalizationAuthorization::None
    );
}

#[test]
fn cleanup_summary_lists_evidence_bound_objects_counts_reason_and_action_in_all_languages() {
    let mut input = input(HumanDecisionProjection::Missing, true);
    input.finalization.state = "verified".into();
    input.finalization.disposition = Some("deleted".into());
    input.finalization.observation_state = Some(FinalizationObservationState::VerifiedDeleted);
    input.finalization.next_action = Some(FinalizationActionProjection {
        id: FinalizationActionId::RecordCloseDecision,
        authorization: FinalizationAuthorization::HumanRequired,
        safety: FinalizationSafety::HumanDecisionOnly,
        argv: None,
        evidence_refs: vec![],
    });
    input.finalization.cleanup = Some(OutcomeFinalizationCleanupProjection {
        deleted_count: 2,
        retained_count: 1,
        unknown_count: 0,
        resources: vec![
            OutcomeFinalizationResource {
                kind: "branch".into(),
                identity: "codex/wi-42".into(),
                state: "deleted".into(),
                disposition: OutcomeFinalizationResourceDisposition::Deleted,
            },
            OutcomeFinalizationResource {
                kind: "worktree".into(),
                identity: "/tmp/wi-42".into(),
                state: "removed".into(),
                disposition: OutcomeFinalizationResourceDisposition::Deleted,
            },
            OutcomeFinalizationResource {
                kind: "pull_request".into(),
                identity: "#42 https://github.com/example/repo/pull/42".into(),
                state: "merged".into(),
                disposition: OutcomeFinalizationResourceDisposition::Retained,
            },
        ],
        reason: "provider branch and worktree were cleaned after merge".into(),
        evidence_refs: vec![
            ".ai/decisions/WI-42.finalize.json".into(),
            "sha256:receipt".into(),
        ],
    });

    for language in ["en", "zh", "ja"] {
        let summary = super::render_human_outcome_with_view(
            &input,
            language,
            super::OutcomeRenderView::Summary,
        );
        let full =
            super::render_human_outcome_with_view(&input, language, super::OutcomeRenderView::Full);
        for text in [&summary, &full] {
            assert!(text.contains("codex/wi-42"), "{language}: {text}");
            assert!(text.contains("/tmp/wi-42"), "{language}: {text}");
            assert!(text.contains("#42"), "{language}: {text}");
            assert!(
                text.contains("provider branch and worktree were cleaned after merge"),
                "{language}: {text}"
            );
            assert!(
                text.contains("2") && text.contains("1"),
                "{language}: {text}"
            );
            assert!(text.contains("record_close_decision"), "{language}: {text}");
        }
    }
}

#[test]
fn validated_receipt_projection_classifies_deleted_retained_and_unknown_without_guessing() {
    let value = serde_json::json!({
        "headPath": ".ai/decisions/WI-42.finalize.json",
        "headDigest": "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        "receipt": {
            "schemaVersion": 1,
            "receiptId": "receipt-42",
            "operationId": "operation-42",
            "repositoryId": "sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
            "workItemId": "WI-42",
            "runtimeVersion": "0.2.105",
            "runtimeDigest": "sha256:cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc",
            "provider": "github",
            "pullRequest": {
                "number": 42,
                "url": "https://github.com/example/repo/pull/42",
                "headRevision": "abcdef1",
                "baseBranch": "main",
                "baseRemote": "origin",
                "baseRevision": "1234567",
                "mergeCommit": "7654321"
            },
            "branch": {
                "name": "codex/wi-42",
                "remote": "origin",
                "headRevision": "abcdef1"
            },
            "worktree": {
                "worktreeId": "wt-42",
                "path": "/tmp/wi-42",
                "branch": "codex/wi-42",
                "headRevision": "abcdef1"
            },
            "before": {
                "pullRequest": "merged",
                "branch": "present",
                "worktree": "clean"
            },
            "after": {
                "pullRequest": "merged",
                "branch": "deleted",
                "worktree": "unknown"
            },
            "result": {
                "disposition": "deleted",
                "failureCodes": [],
                "unknownCodes": []
            },
            "actor": "human:test",
            "authoritySource": "test-policy",
            "reason": "provider cleanup receipt",
            "timestamp": "2026-09-22T00:00:00Z"
        }
    });
    let cleanup = super::finalization_cleanup_projection(&value).expect("cleanup projection");
    assert_eq!(cleanup.deleted_count, 1);
    assert_eq!(cleanup.retained_count, 1);
    assert_eq!(cleanup.unknown_count, 1);
    assert_eq!(cleanup.reason, "provider cleanup receipt");
    assert_eq!(
        cleanup.evidence_refs,
        vec![
            ".ai/decisions/WI-42.finalize.json",
            "receiptDigest:sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
        ]
    );
}

#[test]
fn reobserve_action_is_executable_and_repository_bound() {
    let reobserve = finalization_action_projection_for_context(
        "reobserve_resources_before_cleanup",
        Path::new("/repo"),
        "WI-42",
    );
    assert_eq!(
        reobserve.argv,
        Some(vec![
            "ai-cockpit".into(),
            "work-item".into(),
            "finalize-verify".into(),
            "--repo".into(),
            "/repo".into(),
            "--id".into(),
            "WI-42".into(),
        ])
    );
    assert_eq!(
        reobserve.safety,
        cockpit_protocol::FinalizationSafety::ObserveOnly
    );
    assert_eq!(
        reobserve.authorization,
        cockpit_protocol::FinalizationAuthorization::None
    );
}

#[test]
fn human_renderer_preserves_blockers_and_unknowns_in_summary() {
    let mut input = input(HumanDecisionProjection::Missing, false);
    input.outcome.state = OutcomeState::Unknown;
    input.outcome.decision_state = Some(DecisionState::Red);
    input.outcome.failed_gate = Some("finish.governance".into());
    input.outcome.recovery_condition = Some("repair governance evidence".into());
    input.outcome.unknowns = vec![
        "acceptance_evidence_missing".into(),
        "intent_alignment_missing".into(),
        "user_visible_benefit_not_declared".into(),
    ];
    input.reason_keys = vec![
        "acceptance_evidence_insufficient".into(),
        "intent_alignment_insufficient".into(),
    ];
    let summary =
        super::render_human_outcome_with_view(&input, "en", super::OutcomeRenderView::Summary);
    assert!(summary.contains("acceptance evidence"), "{summary}");
    assert!(summary.contains("intent-alignment"), "{summary}");
    assert!(
        summary.contains("Failed gate: finish.governance"),
        "{summary}"
    );
    assert!(summary.contains("Recovery condition:"), "{summary}");
    assert!(
        summary.contains("User-visible benefit has not been declared"),
        "{summary}"
    );
}

#[test]
fn human_outcome_unknowns_keep_order_and_empty_text_in_three_languages() {
    use super::{OutcomeRenderView, render_human_outcome_with_view};

    let mut fixture = input(HumanDecisionProjection::Missing, false);
    for (language, heading, empty) in [
        ("en", "Unknowns", "Not recorded"),
        ("zh", "未知项", "未记录"),
        ("ja", "不明点", "未記録"),
    ] {
        for view in [OutcomeRenderView::Summary, OutcomeRenderView::Full] {
            fixture.outcome.unknowns = vec!["fixture-unknown-a".into(), "fixture-unknown-z".into()];
            fixture.outcome.human_benefit_report.unknowns.clear();
            let ordered = render_human_outcome_with_view(&fixture, language, view);

            fixture.outcome.unknowns.reverse();
            fixture.outcome.human_benefit_report.unknowns =
                vec!["fixture-unknown-z".into(), "fixture-unknown-a".into()];
            let repeated = render_human_outcome_with_view(&fixture, language, view);
            assert_eq!(repeated, ordered, "{language}");
            assert!(
                repeated.contains("- fixture-unknown-a\n- fixture-unknown-z"),
                "{language}: {repeated}"
            );

            fixture.outcome.unknowns.clear();
            fixture.outcome.human_benefit_report.unknowns.clear();
            let absent = render_human_outcome_with_view(&fixture, language, view);
            assert!(!absent.contains("fixture-unknown-"), "{language}: {absent}");
            if matches!(view, OutcomeRenderView::Full) {
                assert!(
                    absent.contains(&format!("\n{heading}\n- {empty}\n")),
                    "{language}: {absent}"
                );
            }
        }
    }
}

#[test]
fn superseded_history_is_not_rendered_as_current_failure() {
    let mut input = input(HumanDecisionProjection::Missing, false);
    input.outcome.historical_status = Some("superseded".into());
    let text = render_human_outcome(&input, "en");
    assert!(
        text.starts_with("Outcome: 🟡 Superseded historical item"),
        "{text}"
    );
    assert!(text.contains("this is not a current failure"), "{text}");
}

#[test]
fn archive_delivery_segments_reassemble_without_truncation() {
    let body = "x".repeat(super::OUTCOME_DELIVERY_MAX_SEGMENT_CHARS * 2 + 17);
    let delivery_id = Digest::sha256_bytes(b"delivery");
    let archive_id = Digest::sha256_bytes(b"archive");
    let segments =
        super::segment_outcome_delivery_body(&delivery_id, "WI-LONG", &archive_id, "en", &body);
    assert_eq!(segments.len(), 3);
    assert_eq!(segments[0].part, 1);
    assert_eq!(segments[2].part, 3);
    assert_eq!(segments[0].total_parts, 3);
    assert_eq!(
        segments.iter().map(|part| part.body.len()).sum::<usize>(),
        body.len()
    );
    assert_eq!(
        segments
            .iter()
            .map(|part| part.body.as_str())
            .collect::<String>(),
        body
    );
}

#[test]
fn unsupported_historical_material_has_no_finalization_command() {
    let code = cockpit_protocol::FinalizationErrorCode::HistoricalMaterialRecipeUnsupported;
    let (state, action) = super::finalization_state_and_action_for_error(code);
    assert_eq!(state, "historical_unverifiable");
    let mut report = input(HumanDecisionProjection::Missing, true);
    report.finalization =
        super::finalization_projection_from_parts(super::FinalizationProjectionParts {
            root: Path::new("."),
            work_item_id: "WI-RENDER-TEST",
            state,
            error_code: Some(super::FinalizationProjectionError::Known(code)),
            disposition: None,
            action,
            reliable: false,
            diagnostic: None,
        });
    let next = report.finalization.next_action.as_ref().unwrap();
    assert_eq!(next.id, FinalizationActionId::StopAndPreserveEvidence);
    assert!(next.argv.is_none());
    assert!(!report.finalization.reliable);
    for (language, expected) in [
        ("en", "Preserve the original evidence"),
        ("ja", "元の証跡を保持"),
        ("zh", "保留原证据"),
    ] {
        let text = render_human_outcome(&report, language);
        assert!(text.contains(expected), "{text}");
    }
    assert_eq!(
        super::finalization_state_and_action_for_error(
            cockpit_protocol::FinalizationErrorCode::IdentityMismatch
        ),
        ("identity_mismatch", "inspect_binding_and_recovery_evidence")
    );
}

#[test]
fn historical_archive_authority_unavailable_has_no_finalization_command() {
    let code = cockpit_protocol::FinalizationErrorCode::HistoricalArchiveAuthorityUnavailable;
    let (state, action) = super::finalization_state_and_action_for_error(code);
    assert_eq!(state, "historical_unverifiable");
    assert_eq!(action, "stop_and_preserve_historical_archive");
    let mut report = input(HumanDecisionProjection::Missing, true);
    report.finalization =
        super::finalization_projection_from_parts(super::FinalizationProjectionParts {
            root: Path::new("."),
            work_item_id: "WI-RENDER-TEST",
            state,
            error_code: Some(super::FinalizationProjectionError::Known(code)),
            disposition: None,
            action,
            reliable: false,
            diagnostic: None,
        });
    let next = report.finalization.next_action.as_ref().unwrap();
    assert_eq!(next.id, FinalizationActionId::StopAndPreserveEvidence);
    assert!(next.argv.is_none());
    assert!(report.finalization.disposition.is_none());
    assert!(!report.finalization.reliable);
    for (language, expected) in [
        ("en", "original publication authority"),
        ("ja", "公開時の権限を証明できません"),
        ("zh", "发布时的原始授权"),
    ] {
        let text = render_human_outcome(&report, language);
        assert!(text.contains(expected), "{text}");
    }
}

#[test]
fn finalization_projection_preserves_legacy_raw_reasons_without_claiming_an_error_type() {
    use cockpit_protocol::FinalizationErrorCode;

    for (wire, expected) in [
        (
            "resource_finalization_pending",
            FinalizationErrorCode::Unknown,
        ),
        (
            "arbitrary observation diagnostic",
            FinalizationErrorCode::Unknown,
        ),
        (
            "receipt_unreadable",
            FinalizationErrorCode::ReceiptUnreadable,
        ),
    ] {
        let projection = super::finalization_projection_unknown(
            super::FinalizationProjectionError::LegacyRaw(wire),
        );
        assert_eq!(projection.state, "unknown");
        assert_eq!(projection.error_code.as_deref(), Some(wire));
        assert_eq!(
            projection.error.as_ref().map(|error| error.code),
            Some(expected)
        );
        assert_eq!(
            projection.next_action.as_ref().unwrap().id,
            FinalizationActionId::StopAndPreserveEvidence
        );
        assert!(projection.next_action.as_ref().unwrap().argv.is_none());
    }
}

#[test]
fn pending_cleanup_keeps_command_result_distinct_in_localized_summaries() {
    for (result, key, descriptions) in [
        (
            "succeeded",
            "mac_command_succeeded_cleanup_unknown",
            [
                "The command exited successfully",
                "命令已观察到成功退出",
                "コマンドの正常終了を確認しました",
            ],
        ),
        (
            "failed",
            "mac_command_failed_cleanup_unknown",
            [
                "The command failed",
                "命令已观察到失败",
                "コマンドの失敗を確認しました",
            ],
        ),
        (
            "unknown",
            "mac_command_result_unknown_cleanup_unknown",
            [
                "The command result and managed-process reaping are unconfirmed",
                "命令结果与受管理进程回收均无法确认",
                "コマンドの結果と管理対象プロセスの回収を確認できず",
            ],
        ),
    ] {
        let mut item = input(HumanDecisionProjection::Missing, false);
        item.outcome.state = OutcomeState::Unknown;
        let raw = format!(
            "verification_attempt_cleanup_unknown:{result}:attempt:snapshot=current:evidence=receipt"
        );
        item.outcome.unknowns = vec![raw.clone()];
        item.reason_keys = super::governance_reason_keys_from_outcome(&item.outcome);
        assert_eq!(item.reason_keys, [key]);
        for ((language, pending), description) in [
            ("en", "awaits formal verification"),
            ("zh", "仍待正式验证"),
            ("ja", "正式な検証待ち"),
        ]
        .into_iter()
        .zip(descriptions)
        {
            let summary = super::render_human_outcome_with_view(
                &item,
                language,
                super::OutcomeRenderView::Summary,
            );
            assert!(summary.contains(description), "{summary}");
            assert!(summary.contains(pending), "{summary}");
        }
        assert_eq!(item.outcome.unknowns, [raw]);
    }
}
