use cockpit_core::DecisionState;
use cockpit_protocol::{
    FinalizationObservationState, HumanBenefitReport, OutcomeReportBindings, OutcomeReportSections,
    OutcomeState, OutcomeV2, TaskOutcomeReport, UsageAssurance, UsageCoverage, UsageSourceKind,
    UsageSubtotal, UsageSummary, UsageTokenCounts,
};
use cockpit_repository::{
    FinalizationProjection, HumanDecisionProjection, OutcomeRenderInput, OutcomeRenderView,
    render_human_outcome_with_view,
};

const WORK_ITEM: &str = "WI-990004-example";
const REPOSITORY: &str = "sha256:display-only";

fn counts(input: Option<u64>, output: Option<u64>, cached: Option<u64>) -> UsageTokenCounts {
    UsageTokenCounts {
        input_tokens: input,
        output_tokens: output,
        cached_input_tokens: cached,
        reasoning_tokens: None,
    }
}

fn synthetic_usage() -> UsageSummary {
    UsageSummary {
        schema_version: 1,
        work_item_id: WORK_ITEM.into(),
        cutoff: "2026-10-07T00:00:00Z".into(),
        coverage: UsageCoverage::Partial,
        unknown_reasons: vec![
            "caller_reported_usage_only".into(),
            "token_count_unknown".into(),
        ],
        receipt_refs: Vec::new(),
        totals: counts(Some(10), None, Some(3)),
        subtotals: vec![
            UsageSubtotal {
                reported_model: Some("model-b".into()),
                configured_models: vec!["config-b".into()],
                source_kinds: vec![UsageSourceKind::HostReported],
                model_assurance: UsageAssurance::CallerClaim,
                token_assurance: UsageAssurance::CallerClaim,
                role: "reviewer".into(),
                phase: "review".into(),
                record_count: 1,
                counts: counts(Some(10), None, Some(3)),
            },
            UsageSubtotal {
                reported_model: None,
                configured_models: Vec::new(),
                source_kinds: vec![UsageSourceKind::AgentDeclared],
                model_assurance: UsageAssurance::Unknown,
                token_assurance: UsageAssurance::CallerClaim,
                role: "implementer".into(),
                phase: "implementation".into(),
                record_count: 1,
                counts: counts(None, None, None),
            },
        ],
        agent_estimates: vec![counts(Some(7), None, None), counts(None, Some(9), None)],
    }
}

fn synthetic_input() -> OutcomeRenderInput {
    OutcomeRenderInput {
        outcome: OutcomeV2 {
            schema_version: 2,
            source_coverage: None,
            probe_summary: None,
            repository_id: REPOSITORY.into(),
            work_item_id: WORK_ITEM.into(),
            state: OutcomeState::Verified,
            decision_state: Some(DecisionState::Green),
            summary: "synthetic display value".into(),
            acceptance_results: Vec::new(),
            unknowns: Vec::new(),
            evidence_refs: Vec::new(),
            human_benefit_report: HumanBenefitReport {
                state: OutcomeState::Verified,
                user_visible_changes: Vec::new(),
                affected_users: Vec::new(),
                unknowns: Vec::new(),
                evidence_refs: Vec::new(),
            },
            task_outcome_report: Some(TaskOutcomeReport {
                format: "synthetic-display".into(),
                schema_version: 1,
                work_item_id: WORK_ITEM.into(),
                status: OutcomeState::Verified,
                human_status_color: DecisionState::Green,
                bindings: OutcomeReportBindings {
                    repository_id: REPOSITORY.into(),
                    work_item_id: WORK_ITEM.into(),
                    evidence_refs: Vec::new(),
                    repository_snapshot_digest: None,
                },
                sections: OutcomeReportSections::default(),
                usage: Some(synthetic_usage()),
                release: None,
                failed_gate: None,
                file_size: None,
                recovery_condition: None,
            }),
            failed_gate: None,
            recovery_condition: None,
            recovery_decision: None,
            historical_status: None,
            governance_reasons: Vec::new(),
            finalization: None,
        },
        delivery_continuity: None,
        legacy_outcome: None,
        human_decision: HumanDecisionProjection::Missing,
        archived_unclosed: false,
        lifecycle_status: "finish_ready".into(),
        finalization: FinalizationProjection {
            state: "not_observed".into(),
            error_code: None,
            disposition: None,
            action: "use_current_runtime_observation".into(),
            reliable: false,
            observation_state: Some(FinalizationObservationState::NotObserved),
            error: None,
            next_action: None,
            cleanup: None,
        },
        reason_keys: Vec::new(),
        assembly: None,
    }
}

#[test]
fn summary_usage_block_keeps_exact_line_order_for_known_and_unknown_counts() {
    let text = render_human_outcome_with_view(&synthetic_input(), "en", OutcomeRenderView::Summary);
    let starts = text
        .lines()
        .filter(|line| line.starts_with("- Usage coverage:"))
        .count();
    assert_eq!(starts, 1, "{text}");
    let block: Vec<&str> = text
        .lines()
        .skip_while(|line| !line.starts_with("- Usage coverage:"))
        .take_while(|line| !line.is_empty())
        .collect();

    assert_eq!(
        block,
        [
            "- Usage coverage: partial; cutoff: 2026-10-07T00:00:00Z; unknown reasons: caller_reported_usage_only, token_count_unknown; records: 0",
            "- Usage totals: input 10, output unknown, cached input 3, reasoning unknown",
            "- Approximate token usage (agent estimate; excluded from usage totals): input 7, output unknown, cached input unknown, reasoning unknown",
            "- Approximate token usage (agent estimate; excluded from usage totals): input unknown, output 9, cached input unknown, reasoning unknown",
            "- Usage subtotal: reported model model-b; configured model config-b; source labels (caller declared) host-reported; model assurance caller claim; token assurance caller claim; role reviewer; phase review; records 1; input 10, output unknown, cached input 3, reasoning unknown",
            "- Usage subtotal: reported model not reported; configured model not reported; source labels (caller declared) agent-declared; model assurance unknown; token assurance caller claim; role implementer; phase implementation; records 1; input unknown, output unknown, cached input unknown, reasoning unknown",
        ]
    );
}
