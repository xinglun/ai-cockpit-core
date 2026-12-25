use cockpit_core::{
    ActionKind, AuthorityState, DecisionState, EvidenceState, GovernanceInput, evaluate,
};

fn base_input() -> GovernanceInput {
    GovernanceInput {
        scope: vec!["src/**".into()],
        out_of_scope: vec![".git/**".into()],
        changed_paths: vec!["src/lib.rs".into()],
        action: ActionKind::Write,
        authority: AuthorityState::Authorized,
        evidence: EvidenceState::Complete,
        untrusted_material: false,
        test_weakening: false,
        coverage_weakening: false,
        explicit_blockers: vec![],
        explicit_unknowns: vec![],
        outcome_state_override: None,
        authority_override: None,
    }
}

#[test]
fn scope_exceeded_is_red_and_has_safe_action() {
    let mut input = base_input();
    input.changed_paths.push("tests/secret.rs".into());

    let decision = evaluate(input);

    assert_eq!(decision.state, DecisionState::Red);
    assert!(
        decision
            .blockers
            .iter()
            .any(|item| item == "scope_exceeded")
    );
    assert!(
        decision
            .safe_actions
            .iter()
            .any(|item| item == "stop_and_request_new_contract")
    );
}

#[test]
fn filename_glob_scope_matches_without_crossing_directories() {
    let mut input = base_input();
    input.scope = vec!["docs/reference/ci-quality-gates*.md".into()];
    input.changed_paths = vec!["docs/reference/ci-quality-gates.zh-CN.md".into()];

    let decision = evaluate(input.clone());

    assert_eq!(decision.state, DecisionState::Green);
    assert!(decision.blockers.is_empty());

    input.changed_paths = vec!["docs/reference/nested/ci-quality-gates.md".into()];
    let decision = evaluate(input);
    assert_eq!(decision.state, DecisionState::Red);
    assert!(
        decision
            .blockers
            .iter()
            .any(|item| item == "scope_exceeded")
    );
}

#[test]
fn scope_membership_keeps_component_stars_and_explicit_recursion_distinct() {
    for (scope, excluded, path, expected) in [
        ("*", None, "fixture.txt", None),
        ("*", None, "area/fixture.txt", Some("scope_exceeded")),
        ("**", Some("*"), "area/fixture.txt", None),
        ("**", Some("*"), "fixture.txt", Some("out_of_scope_changed")),
        ("area/**", None, "area/deep/fixture.txt", None),
        (
            "area/*.txt",
            None,
            "area/deep/fixture.txt",
            Some("scope_exceeded"),
        ),
        (r"area\*.txt", None, "area/fixture.txt", None),
        ("area/*.txt", None, r"area\fixture.txt", None),
        (
            "area/file?.txt",
            None,
            "area/file1.txt",
            Some("scope_exceeded"),
        ),
        (
            "**",
            Some("area/file?.txt"),
            "area/file1.txt",
            Some("out_of_scope_changed"),
        ),
        ("**", Some("other/file?.txt"), "area/file1.txt", None),
        ("**", None, "../fixture.txt", Some("scope_exceeded")),
        ("**", None, r"C:\area\fixture.txt", Some("scope_exceeded")),
    ] {
        let mut input = base_input();
        input.scope = vec![scope.to_owned()];
        input.out_of_scope = excluded.into_iter().map(str::to_owned).collect();
        input.changed_paths = vec![path.to_owned()];
        let decision = evaluate(input);
        assert_eq!(
            decision.blockers,
            expected.into_iter().map(str::to_owned).collect::<Vec<_>>(),
            "scope {scope:?}, excluded {excluded:?}, path {path:?}"
        );
    }
}

#[test]
fn missing_evidence_is_yellow_and_never_passes() {
    let mut input = base_input();
    input.evidence = EvidenceState::Missing;

    let decision = evaluate(input);

    assert_eq!(decision.state, DecisionState::Yellow);
    assert!(
        decision
            .unknowns
            .iter()
            .any(|item| item == "required_evidence_missing")
    );
    assert_ne!(decision.state, DecisionState::Green);
}

#[test]
fn destructive_action_without_authority_is_yellow_and_requires_human_decision() {
    let mut input = base_input();
    input.action = ActionKind::Destructive;
    input.authority = AuthorityState::Missing;

    let decision = evaluate(input);

    assert_eq!(decision.state, DecisionState::Yellow);
    assert!(
        decision
            .unknowns
            .iter()
            .any(|item| item == "destructive_change_without_authority")
    );
    assert_eq!(decision.outcome_state, "needs_human_decision");
    let request = decision
        .human_decision_request
        .expect("structured human decision request");
    assert_eq!(request.status, "needs_human_confirmation");
    assert_eq!(request.recommended_option, "complete_contract");
    assert!(!request.options.is_empty());
    assert!(!request.resume_condition.is_empty());
}

#[test]
fn coverage_weakening_is_yellow_and_requires_human_decision() {
    let mut input = base_input();
    input.coverage_weakening = true;

    let decision = evaluate(input);

    assert_eq!(decision.state, DecisionState::Yellow);
    assert!(
        decision
            .unknowns
            .iter()
            .any(|item| item == "coverage_weakening")
    );
    assert_eq!(decision.outcome_state, "needs_human_decision");
}

#[test]
fn trusted_complete_bounded_change_is_green() {
    let decision = evaluate(base_input());

    assert_eq!(decision.state, DecisionState::Green);
    assert!(decision.blockers.is_empty());
    assert!(decision.unknowns.is_empty());
}

#[test]
fn recomputing_effective_state_preserves_pending_human_review() {
    let mut input = base_input();
    input.action = ActionKind::Destructive;
    input.authority = AuthorityState::Missing;
    let mut decision = evaluate(input);
    let required_checks = decision.required_checks.clone();
    assert!(decision.human_decision_request.is_some());

    decision.unknowns.clear();
    decision.recompute_state_from_effective_facts();

    assert_eq!(decision.state, DecisionState::Yellow);
    assert_eq!(
        decision.review_state.as_deref(),
        Some("needs_human_confirmation")
    );
    assert_eq!(decision.outcome_state, "needs_human_decision");
    assert_eq!(decision.required_checks, required_checks);
    assert!(decision.human_decision_request.is_some());
}
