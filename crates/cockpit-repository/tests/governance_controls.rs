use cockpit_core::Digest;
use cockpit_protocol::{Contract, RuntimeContext};
use cockpit_repository::{
    FINAL_DIMENSIONS, scenario_coverage_preflight_unknowns, validate_acceptance_evidence_values,
    validate_contract_summary_controls_with_runtime, validate_final_dimensions_value,
    validate_intent_alignment_values, validate_scenario_coverage_values,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use tempfile::tempdir;

fn contract(risk: &str, intent: &str, acceptance: Vec<&str>) -> Contract {
    Contract {
        protocol_version: 1,
        contract_version: None,
        repository_id: "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
            .parse()
            .unwrap(),
        work_item_id: "WI-122".into(),
        mode: Some("implementation".into()),
        title: None,
        state: Some("implementation_active".into()),
        created_at: None,
        intent: intent.into(),
        goal: "test".into(),
        scope: vec!["crates/**".into()],
        out_of_scope: vec![],
        risk: risk.into(),
        authority: "authorized".into(),
        acceptance_criteria: acceptance.into_iter().map(str::to_owned).collect(),
        required_evidence_classes: vec!["verification".into()],
        sources: vec![],
        verification: vec![],
        base_revision: "abc".into(),
        project_profile_digest: Digest::sha256_bytes(b"profile"),
        repository_snapshot_digest: Digest::sha256_bytes(b"snapshot"),
        resource_context: None,
        base_commit: None,
        baseline_dirty_paths: Vec::new(),
        archive_sequence: None,
        resume_history: Vec::new(),
        predecessor_work_item_id: None,
        predecessor_contract_digest: None,
        recovery_decision_path: None,
        synchronization_checkpoint: None,
        synchronization_history: Vec::new(),
        guidelines: Vec::new(),
        formal_verification: None,
        acceptance: None,
        pre_review_warnings: Vec::new(),
        authority_evidence: None,
        operation: None,
        governance_policy: None,
        problem_statement: None,
        risk_assessment: None,
        agent_capability: None,
        execution_decision: None,
        destructive_change_policy: None,
        rollback_note: None,
        rollback_plan: None,
        unknowns: Vec::new(),
        not_codable: None,
        scenario_coverage: None,
        concurrency_boundary: None,
        checkpoint_policy: None,
        human_decision_points: None,
        documentation_impact: None,
        performance_impact: None,
        residual_risk_expectation: None,
        governance_profile: None,
        requested_operation: None,
        implementation_surface: None,
        restricted_write_approval: None,
        adoption_bootstrap_paths: Vec::new(),
        required_runtime_capabilities: Vec::new(),
    }
}

#[test]
fn legacy_operation_and_scenario_coverage_keep_separate_thresholds() {
    for (risk, operation, expected_operation, scenario_required) in [
        ("low", None, "modify_source", false),
        ("normal", None, "modify_source", false),
        ("HIGH", None, "modify_source", true),
        ("DeStRuCtIvE action", None, "production_destructive", true),
        ("DeStRuCtIvE action", Some("release"), "release", true),
        ("low", Some("ci"), "ci", true),
        (
            "normal",
            Some("explicit_private_operation"),
            "explicit_private_operation",
            false,
        ),
    ] {
        let mut typed = contract(risk, "test", vec![]);
        typed.operation = operation.map(str::to_owned);
        assert_eq!(
            cockpit_repository::verification_operation_for_contract(&typed),
            expected_operation
        );
        assert_eq!(
            scenario_coverage_preflight_unknowns(&serde_json::to_value(&typed).unwrap())
                .contains(&"scenario_coverage_required_for_high_risk".to_owned()),
            scenario_required,
            "{risk} {operation:?}",
        );
    }
}

#[test]
fn high_risk_scenario_coverage_fails_closed_until_verified() {
    let contract = json!({"risk": "high"});
    let (state, unknowns, findings) = validate_scenario_coverage_values(&contract, &json!({}));
    assert_eq!(state, "blocked");
    assert!(
        unknowns
            .iter()
            .any(|item| item == "scenario_coverage_required_for_high_risk")
    );
    assert!(
        findings
            .iter()
            .any(|item| item.code == "scenario_coverage_required_for_high_risk")
    );

    let contract = json!({
        "risk": "high",
        "scenarioCoverage": [{"scenario":"tamper","required":true,"status":"verified","evidence":["tests/tamper.rs"]}]
    });
    let summary = json!({
        "scenarioCoverage": [{"scenario":"tamper","required":true,"status":"verified","evidence":["tests/tamper.rs"]}]
    });
    let (state, unknowns, findings) = validate_scenario_coverage_values(&contract, &summary);
    assert_eq!(state, "verified");
    assert!(unknowns.is_empty());
    assert!(findings.is_empty());

    let (_, _, findings) = validate_scenario_coverage_values(
        &json!({
            "risk": "high",
            "scenarioCoverage": [{"scenario":"tamper","required":true,"status":"verified","evidence":["tests/tamper.rs"]}]
        }),
        &json!({
            "scenarioCoverage": [{"scenario":"other","required":true,"status":"verified","evidence":["tests/other.rs"]}]
        }),
    );
    assert!(
        findings
            .iter()
            .any(|item| item.code == "scenario_contract_summary_mismatch")
    );

    assert_eq!(
        scenario_coverage_preflight_unknowns(&json!({"risk":"high"})),
        vec!["scenario_coverage_required_for_high_risk"]
    );
    assert_eq!(
        scenario_coverage_preflight_unknowns(&json!({
            "risk":"high",
            "scenarioCoverage":[{"scenario":"rollback","required":true,"status":"unverified","evidence":[]}]
        })),
        vec!["required_scenario_unverified:rollback"]
    );
}

#[test]
fn scenario_shape_is_checked_without_making_low_risk_coverage_mandatory() {
    let (state, unknowns, findings) = validate_scenario_coverage_values(
        &json!({"risk": "low", "scenarioCoverage": []}),
        &json!({}),
    );
    assert_eq!(state, "not_applicable");
    assert!(unknowns.is_empty());
    assert!(findings.is_empty());

    let (state, unknowns, findings) = validate_scenario_coverage_values(
        &json!({
            "risk": "low",
            "scenarioCoverage": [{"scenario":"malformed","required":true,"status":"verified","evidence":[]}]
        }),
        &json!({}),
    );
    assert_eq!(state, "blocked");
    assert_eq!(unknowns, vec!["scenario_coverage_invalid"]);
    assert!(
        findings
            .iter()
            .any(|item| item.code == "scenario_coverage_invalid")
    );
}

#[test]
fn explicit_scenario_required_flags_and_exact_names_are_preserved_at_every_risk() {
    for risk in ["low", "normal", "high"] {
        let contract = json!({
            "risk": risk,
            "scenarioCoverage": [
                {"scenario":"a","required":true,"status":"unverified","evidence":[]},
                {"scenario":"b","required":false,"status":"unverified","evidence":[]}
            ]
        });
        let downgraded = json!({"scenarioCoverage": [
            {"scenario":"a","required":false,"status":"unverified","evidence":[]},
            {"scenario":"b","required":false,"status":"unverified","evidence":[]}
        ]});
        let (state, _, findings) = validate_scenario_coverage_values(&contract, &downgraded);
        assert_eq!(state, "blocked", "{risk}");
        assert!(
            findings
                .iter()
                .any(|item| item.code == "scenario_required_contract_mismatch"),
            "{risk}"
        );

        let duplicated = json!({"scenarioCoverage": [
            {"scenario":"a","required":true,"status":"verified","evidence":["a"]},
            {"scenario":"b","required":false,"status":"verified","evidence":["b"]},
            {"scenario":"b","required":false,"status":"verified","evidence":["b"]}
        ]});
        let (state, _, findings) = validate_scenario_coverage_values(&contract, &duplicated);
        assert_eq!(state, "blocked", "{risk}");
        assert!(
            findings.iter().any(|item| item.code == "scenario_duplicate"
                || item.code == "scenario_contract_summary_mismatch"),
            "{risk}"
        );

        let exact = json!({"scenarioCoverage": [
            {"scenario":"b","required":false,"status":"unverified","evidence":[]},
            {"scenario":"a","required":true,"status":"verified","evidence":["a"]}
        ]});
        assert_eq!(
            validate_scenario_coverage_values(&contract, &exact).0,
            "verified",
            "{risk}"
        );
    }
}

#[test]
fn acceptance_ids_preserve_legacy_and_validate_numbered_evidence() {
    let legacy = contract("normal", "", vec!["works"]);
    let (state, _, findings) = validate_acceptance_evidence_values(&legacy, &json!({}));
    assert_eq!(state, "not_applicable");
    assert!(findings.is_empty());

    let numbered = contract("normal", "intent", vec!["A1: works", "A2: recovers"]);
    let (state, unknowns, _) = validate_acceptance_evidence_values(&numbered, &json!({}));
    assert_eq!(state, "unknown");
    assert!(
        unknowns
            .iter()
            .any(|item| item == "acceptance_evidence_missing")
    );

    let summary = json!({"acceptanceEvidence": [
        {"acceptanceId":"A1","evidence":[{"type":"test","path":"tests/a.rs","locator":"case_a","verification":"passed"}]},
        {"acceptanceId":"A2","evidence":[{"type":"test","path":"tests/b.rs","locator":"case_b","verification":"passed"}]}
    ]});
    let (state, unknowns, findings) = validate_acceptance_evidence_values(&numbered, &summary);
    assert_eq!(state, "verified");
    assert!(unknowns.is_empty());
    assert!(findings.is_empty());

    let mixed = contract("normal", "intent", vec!["A: works", "legacy works"]);
    let (state, unknowns, findings) = validate_acceptance_evidence_values(
        &mixed,
        &json!({
            "acceptanceEvidence": [
                {"acceptanceId":"A","evidence":[{"type":"test","path":"tests/a.rs","locator":"case_a","verification":"passed"}]}
            ]
        }),
    );
    assert_eq!(state, "verified");
    assert!(unknowns.is_empty());
    assert!(findings.is_empty());
}

#[test]
fn prose_colons_do_not_create_acceptance_id_requirements() {
    let contract = contract(
        "high",
        "intent",
        vec!["Acceptance recovery consumes the Rust strategy: retry the affected phase"],
    );

    let (state, unknowns, findings) = validate_acceptance_evidence_values(&contract, &json!({}));

    assert_eq!(state, "not_applicable");
    assert!(unknowns.is_empty());
    assert!(findings.is_empty());
}

#[test]
fn lettered_acceptance_sections_support_evidence_mapping() {
    let contract = contract("high", "intent", vec!["A: first", "B: second", "C: third"]);
    let evidence = |id: &str| {
        json!({
            "acceptanceId": id,
            "evidence": [{
                "type": "test",
                "path": "tests/governance.rs",
                "locator": "lettered_acceptance",
                "verification": "passed"
            }]
        })
    };
    let summary = json!({
        "acceptanceEvidence": [evidence("A"), evidence("B"), evidence("C")]
    });

    let (state, unknowns, findings) = validate_acceptance_evidence_values(&contract, &summary);
    assert_eq!(state, "verified");
    assert!(unknowns.is_empty());
    assert!(findings.is_empty());
}

#[test]
fn intent_alignment_never_invents_resolution() {
    let contract = contract("normal", "human intent", vec![]);
    let (state, unknowns, _) = validate_intent_alignment_values(&contract, &json!({}));
    assert_eq!(state, "unknown");
    assert!(
        unknowns
            .iter()
            .any(|item| item == "intent_alignment_missing")
    );

    let (state, _, _) = validate_intent_alignment_values(
        &contract,
        &json!({"intentAlignment":{"state":"resolved","evidence":["decision.md"]}}),
    );
    assert_eq!(state, "resolved");
    for (alignment, expected) in [
        (json!({"state":"resolved", "evidence":[]}), "blocked"),
        (json!({"state":"unresolved"}), "blocked"),
        (
            json!({"state":"unresolved", "reason":"need exact owner evidence"}),
            "unresolved",
        ),
        (json!({"state":"unknown"}), "unknown"),
        (json!({"state":"invalid"}), "blocked"),
    ] {
        let (state, _, _) =
            validate_intent_alignment_values(&contract, &json!({"intentAlignment":alignment}));
        assert_eq!(state, expected);
    }
}

fn final_receipt(decision: &str) -> Value {
    let dimensions = FINAL_DIMENSIONS
        .iter()
        .map(|name| {
            (
                (*name).to_owned(),
                json!({"status": if *name == "real_adopter" || *name == "provider_evidence" { "verified" } else { "conditional" }, "evidence":[format!("evidence/{name}.json")]}),
            )
        })
        .collect::<BTreeMap<_, _>>();
    json!({
        "schemaVersion": 1,
        "repositoryId": "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        "workItemId": "WI-122",
        "contractDigest": "sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
        "summaryDigest": "sha256:cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc",
        "runtimeVersion": "0.2.10",
        "runtimeDigest": "sha256:dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd",
        "decision": decision,
        "dimensions": dimensions,
        "limitations": []
    })
}

#[test]
fn final_dimensions_require_exact_reference_set_and_go_prerequisites() {
    let report = validate_final_dimensions_value(
        &final_receipt("GO"),
        Some("sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"),
        Some("WI-122"),
    );
    assert_eq!(report.state, "verified");
    assert_eq!(report.decision.as_deref(), Some("GO"));

    let runtime = RuntimeContext {
        runtime_version: "0.2.10".into(),
        protocol_version: 1,
        runtime_digest: "sha256:dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd"
            .parse()
            .unwrap(),
    };
    let report = cockpit_repository::validate_final_dimensions_value_with_runtime(
        &final_receipt("GO"),
        None,
        Some("WI-122"),
        Some(&runtime),
    );
    assert_eq!(report.state, "verified");
    let foreign_runtime = RuntimeContext {
        runtime_digest: "sha256:eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee"
            .parse()
            .unwrap(),
        ..runtime
    };
    let report = cockpit_repository::validate_final_dimensions_value_with_runtime(
        &final_receipt("GO"),
        None,
        Some("WI-122"),
        Some(&foreign_runtime),
    );
    assert_eq!(report.state, "blocked");
    assert!(
        report
            .findings
            .iter()
            .any(|item| item.code == "final_runtime_digest_mismatch")
    );

    let mut malformed = final_receipt("GO");
    malformed["dimensions"]
        .as_object_mut()
        .unwrap()
        .remove("installation");
    let report = validate_final_dimensions_value(&malformed, None, Some("WI-122"));
    assert_eq!(report.state, "blocked");
    assert!(
        report
            .unknowns
            .iter()
            .any(|item| item == "final_dimension_missing:installation")
    );

    let mut four_d = final_receipt("CONDITIONAL_GO");
    four_d["fourPillarProjection"] = json!({"4D": ["forbidden"]});
    let report = validate_final_dimensions_value(&four_d, None, Some("WI-122"));
    assert_eq!(report.state, "blocked");
    assert!(
        report
            .findings
            .iter()
            .any(|item| item.code == "ambiguous_four_dimension_field")
    );
}

#[test]
fn final_dimensions_context_mismatches_are_independent_and_optional() {
    let value = final_receipt("GO");
    let repo = value["repositoryId"].as_str().unwrap();
    let wi = value["workItemId"].as_str().unwrap();
    let runtime = RuntimeContext {
        runtime_version: value["runtimeVersion"].as_str().unwrap().into(),
        protocol_version: 1,
        runtime_digest: value["runtimeDigest"].as_str().unwrap().parse().unwrap(),
    };
    let wrong_version = RuntimeContext {
        runtime_version: "0.2.11".into(),
        ..runtime.clone()
    };
    let wrong_digest = RuntimeContext {
        runtime_digest: Digest::sha256_bytes(b"different runtime"),
        ..runtime.clone()
    };
    let cases = [
        (Some(repo), Some(wi), Some(&runtime), None),
        (None, None, None, None),
        (
            Some("another repository"),
            Some(wi),
            Some(&runtime),
            Some("final_dimensions_repository_mismatch"),
        ),
        (
            Some(repo),
            Some("WI-123"),
            Some(&runtime),
            Some("final_dimensions_work_item_mismatch"),
        ),
        (
            Some(repo),
            Some(wi),
            Some(&wrong_version),
            Some("final_runtime_version_mismatch"),
        ),
        (
            Some(repo),
            Some(wi),
            Some(&wrong_digest),
            Some("final_runtime_digest_mismatch"),
        ),
    ];
    for (expected_repo, expected_wi, expected_runtime, mismatch) in cases {
        let report = cockpit_repository::validate_final_dimensions_value_with_runtime(
            &value,
            expected_repo,
            expected_wi,
            expected_runtime,
        );
        let mismatches: Vec<_> = report
            .findings
            .iter()
            .filter_map(|finding| match finding.code.as_str() {
                code @ ("final_dimensions_repository_mismatch"
                | "final_dimensions_work_item_mismatch"
                | "final_runtime_version_mismatch"
                | "final_runtime_digest_mismatch") => Some(code),
                _ => None,
            })
            .collect();
        assert_eq!(mismatches, mismatch.into_iter().collect::<Vec<_>>());
        assert_eq!(
            report.state,
            if mismatch.is_some() {
                "blocked"
            } else {
                "verified"
            }
        );
    }
    let same_prefix_repo = format!("{}b", &repo[..repo.len() - 1]);
    let same_prefix_digest: Digest = format!(
        "{}e",
        &runtime.runtime_digest.as_str()[..runtime.runtime_digest.as_str().len() - 1]
    )
    .parse()
    .unwrap();
    let digest_only = RuntimeContext {
        runtime_digest: same_prefix_digest.clone(),
        ..runtime.clone()
    };
    let both_runtime = RuntimeContext {
        runtime_version: wrong_version.runtime_version.clone(),
        runtime_digest: same_prefix_digest,
        ..runtime.clone()
    };
    for expected_repo in [None, Some(repo), Some(same_prefix_repo.as_str())] {
        for expected_wi in [None, Some(wi), Some("WI-123")] {
            for expected_runtime in [
                None,
                Some(&runtime),
                Some(&wrong_version),
                Some(&digest_only),
                Some(&both_runtime),
            ] {
                let report = cockpit_repository::validate_final_dimensions_value_with_runtime(
                    &value,
                    expected_repo,
                    expected_wi,
                    expected_runtime,
                );
                let mut expected = Vec::new();
                if expected_repo.is_some_and(|value| value != repo) {
                    expected.push("final_dimensions_repository_mismatch");
                }
                if expected_wi.is_some_and(|value| value != wi) {
                    expected.push("final_dimensions_work_item_mismatch");
                }
                if expected_runtime
                    .is_some_and(|value| value.runtime_version != runtime.runtime_version)
                {
                    expected.push("final_runtime_version_mismatch");
                }
                if expected_runtime
                    .is_some_and(|value| value.runtime_digest != runtime.runtime_digest)
                {
                    expected.push("final_runtime_digest_mismatch");
                }
                let mismatches = report
                    .findings
                    .iter()
                    .filter_map(|finding| match finding.code.as_str() {
                        code @ ("final_dimensions_repository_mismatch"
                        | "final_dimensions_work_item_mismatch"
                        | "final_runtime_version_mismatch"
                        | "final_runtime_digest_mismatch") => Some(code),
                        _ => None,
                    })
                    .collect::<Vec<_>>();
                assert_eq!(mismatches, expected);
                assert_eq!(
                    report.state,
                    if expected.is_empty() {
                        "verified"
                    } else {
                        "blocked"
                    }
                );
            }
        }
    }
}

#[test]
fn summary_final_dimensions_are_bound_to_current_runtime_in_lifecycle_controls() {
    let contract = contract("normal", "", vec![]);
    let current = RuntimeContext {
        runtime_version: "0.2.10".into(),
        protocol_version: 1,
        runtime_digest: "sha256:eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee"
            .parse()
            .unwrap(),
    };
    let summary = json!({"finalDimensions": final_receipt("CONDITIONAL_GO")});
    let report = validate_contract_summary_controls_with_runtime(
        &contract,
        &serde_json::to_value(&contract).unwrap(),
        &summary,
        &current,
    );
    assert_eq!(report.state, "blocked");
    assert!(
        report
            .findings
            .iter()
            .any(|item| item.code == "final_runtime_digest_mismatch")
    );
}

#[test]
fn malformed_amendment_invalidation_marker_fails_closed() {
    let contract = contract("normal", "intent", vec![]);
    let current = RuntimeContext {
        runtime_version: "0.2.10".into(),
        protocol_version: 1,
        runtime_digest: Digest::sha256_bytes(b"controls-runtime"),
    };
    let summary = json!({
        "verificationInvalidatedByContractAmendment": {
            "contractHash": "sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
        }
    });
    let report = validate_contract_summary_controls_with_runtime(
        &contract,
        &serde_json::to_value(&contract).unwrap(),
        &summary,
        &current,
    );
    assert!(
        report
            .findings
            .iter()
            .any(|item| item.code == "required_verification_invalidation_malformed")
    );
}

#[test]
fn recording_controls_is_bounded_to_projection_fields() {
    let directory = tempdir().unwrap();
    let summary_dir = directory.path().join(".ai/work-items/active");
    fs::create_dir_all(&summary_dir).unwrap();
    let summary_path = summary_dir.join("WI-CONTROLS.summary.json");
    fs::write(
        &summary_path,
        r#"{"state":"checkpointed","checkpointCount":1}"#,
    )
    .unwrap();
    let updated = cockpit_repository::record_work_item_governance_controls(
        directory.path(),
        "WI-CONTROLS",
        &json!({"intentAlignment":{"state":"unknown"}}),
    )
    .unwrap();
    assert_eq!(updated["intentAlignment"]["state"], "unknown");
    assert_eq!(updated["state"], "checkpointed");
    let error = cockpit_repository::record_work_item_governance_controls(
        directory.path(),
        "WI-CONTROLS",
        &json!({"state":"finish_ready"}),
    )
    .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("unsupported governance projection")
    );
}

#[test]
fn recording_controls_rejects_invalid_acceptance_id_before_writing() {
    let directory = tempdir().unwrap();
    let active = directory.path().join(".ai/work-items/active");
    fs::create_dir_all(&active).unwrap();
    let contract_value = contract(
        "normal",
        "intent",
        vec!["A: works", "Bbroken: legacy works"],
    );
    fs::write(
        active.join("WI-CONTROLS-SHAPE.contract.json"),
        serde_json::to_vec_pretty(&contract_value).unwrap(),
    )
    .unwrap();
    let summary_path = active.join("WI-CONTROLS-SHAPE.summary.json");
    fs::write(&summary_path, r#"{"state":"checkpointed"}"#).unwrap();

    let error = cockpit_repository::record_work_item_governance_controls(
        directory.path(),
        "WI-CONTROLS-SHAPE",
        &json!({
            "acceptanceEvidence": [
                {"acceptanceId":"A","evidence":[{"type":"test","path":"tests/a.rs","locator":"case_a","verification":"passed"}]}
            ]
        }),
    )
    .expect_err("invalid Contract/Summary controls must be rejected before persistence");
    assert!(error.to_string().contains("acceptance_id_invalid"));
    let persisted: Value = serde_json::from_slice(&fs::read(summary_path).unwrap()).unwrap();
    assert!(persisted.get("acceptanceEvidence").is_none());
}

#[cfg(unix)]
#[test]
fn active_control_inputs_reject_summary_symlinks() {
    use std::os::unix::fs::symlink;

    let directory = tempdir().unwrap();
    let active = directory.path().join(".ai/work-items/active");
    fs::create_dir_all(&active).unwrap();
    fs::write(
        active.join("WI-SYMLINK.contract.json"),
        serde_json::to_vec(&contract("normal", "", vec![])).unwrap(),
    )
    .unwrap();
    let real_summary = directory.path().join("summary.json");
    fs::write(&real_summary, r#"{"state":"checkpointed"}"#).unwrap();
    symlink(&real_summary, active.join("WI-SYMLINK.summary.json")).unwrap();
    let error =
        cockpit_repository::validate_work_item_governance_controls(directory.path(), "WI-SYMLINK")
            .unwrap_err();
    assert!(error.to_string().contains("regular non-symlink"));
}
