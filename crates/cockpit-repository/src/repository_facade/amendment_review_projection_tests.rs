use super::*;

fn fixture() -> tempfile::TempDir {
    let root = tempfile::tempdir().expect("fixture directory");
    fs::write(root.path().join("README.md"), "fixture\n").expect("README");
    for args in [
        vec!["init", "-q", "--initial-branch=main"],
        vec!["config", "core.autocrlf", "false"],
        vec!["add", "."],
        vec![
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-qm",
            "fixture",
        ],
    ] {
        assert!(
            std::process::Command::new("git")
                .args(args)
                .current_dir(root.path())
                .status()
                .expect("git")
                .success()
        );
    }
    attach(root.path()).expect("attach");
    start_work_item_with_options(
        root.path(),
        "WI-REVIEW-PROJECTION",
        "test review projection",
        "preserve blocking facts",
        &["README.md".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            risk: "normal".into(),
            ..WorkItemStartOptions::default()
        },
    )
    .expect("start");
    let contract_path = root
        .path()
        .join(".ai/work-items/active/WI-REVIEW-PROJECTION.contract.json");
    let request = serde_json::from_value(serde_json::json!({
            "schemaVersion":1, "changeId":"sensitive-review", "expectedContractDigest":contract_digest(&contract_path).expect("digest"),
            "reason":"isolated native amendment fixture", "changes":[{"path":"/scope","operation":"add","value":"src/**"}]
        })).expect("request");
    contract_amendment::apply_work_item_contract_amendment(
        root.path(),
        "WI-REVIEW-PROJECTION",
        &request,
        &RuntimeContext {
            protocol_version: 1,
            runtime_version: "1.0.1".into(),
            runtime_digest: Digest::sha256_bytes(b"isolated fixture Runtime"),
        },
    )
    .expect("native amendment");
    root
}

fn assert_preserved(invalid_receipt: bool) {
    let root = fixture();
    let contract = read_contract(
        &root
            .path()
            .join(".ai/work-items/active/WI-REVIEW-PROJECTION.contract.json"),
    )
    .expect("Contract");
    if invalid_receipt {
        let path = root
            .path()
            .join(".ai/work-items/active/WI-REVIEW-PROJECTION.summary.json");
        let mut summary = read_json(&path).expect("Summary");
        summary["decisionEvidence"] =
            serde_json::json!({"schemaVersion":999,"repositoryId":"foreign"});
        atomic_json(&path, &summary).expect("isolated invalid evidence");
    }
    for (state, outcome, blockers) in [
        (
            DecisionState::Red,
            "blocked",
            vec!["fixture_finding".to_owned()],
        ),
        (DecisionState::Red, "blocked", vec![]),
        (DecisionState::Yellow, "blocked", vec![]),
        (
            DecisionState::Yellow,
            "verification_pending",
            vec!["fixture_finding".to_owned()],
        ),
    ] {
        let before = GovernanceDecision {
            state: state.clone(),
            blockers: blockers.clone(),
            unknowns: vec!["retained_unknown".into()],
            raw_scanner_unknowns: vec![],
            material_manifest_digest: None,
            review_receipt_digest: None,
            review_assurance: None,
            effective_unknowns: vec![],
            safe_actions: vec![],
            required_checks: vec![],
            authority: "authorized".into(),
            outcome_state: outcome.into(),
            review_state: None,
            human_decision_request: None,
        };
        let after = apply_preflight_review_evidence(root.path(), &contract, before, false)
            .expect("projection");
        assert_eq!(
            after.state, state,
            "review must preserve the original decision state"
        );
        assert_eq!(
            after.outcome_state, outcome,
            "review must preserve the original outcome state"
        );
        assert_eq!(
            after.blockers, blockers,
            "review must preserve every original blocker"
        );
        assert!(after.unknowns.contains(&"retained_unknown".to_owned()));
        assert!(
            after.human_decision_request.is_some(),
            "pending review remains explicit"
        );
    }
}

#[test]
fn amendment_review_projection_keeps_missing_receipt_blocking_facts() {
    assert_preserved(false);
}

#[test]
fn amendment_review_projection_keeps_invalid_receipt_blocking_facts() {
    assert_preserved(true);
}
