use cockpit_core::DecisionState;
use cockpit_protocol::{FinalizationObservationState, HumanBenefitReport, OutcomeState, OutcomeV2};
use cockpit_repository::{
    FinalizationProjection, HumanDecisionProjection, OutcomeRenderInput, OutcomeRenderView,
    render_human_outcome_with_view,
};

const WORK_ITEM: &str = "WI-990003-example";

fn verified_display_value() -> OutcomeV2 {
    OutcomeV2 {
        schema_version: 2,
        source_coverage: None,
        probe_summary: None,
        repository_id: "sha256:display-only".into(),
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
fn human_outcome_first_line_has_status_headline_and_work_item_id_in_three_languages() {
    let input = OutcomeRenderInput {
        outcome: verified_display_value(),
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
    };

    for (language, first_line) in [
        (
            "en",
            "Outcome: 🟢 Declared verification passed — WI-990003-example",
        ),
        ("zh-CN", "Outcome: 🟢 已声明的验证通过 — WI-990003-example"),
        ("ja", "Outcome: 🟢 宣言された検証済み — WI-990003-example"),
    ] {
        for view in [OutcomeRenderView::Summary, OutcomeRenderView::Full] {
            let text = render_human_outcome_with_view(&input, language, view);
            assert_eq!(text.lines().next(), Some(first_line), "{language} {view:?}");
        }
    }

    let json = serde_json::to_string(&input.outcome).expect("display value serializes");
    assert!(!json.starts_with("Outcome:"));
    let value: serde_json::Value = serde_json::from_str(&json).expect("display value is JSON");
    assert!(value.is_object());
    assert_eq!(value["workItemId"], WORK_ITEM);
}
