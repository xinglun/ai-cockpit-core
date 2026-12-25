use cockpit_core::Digest;
use cockpit_repository::{
    TestFindingDecision, TestFindingDisposition, TestFindingItem, TestFindingPlan,
    validate_test_finding_decision,
};

fn digest(label: &str) -> Digest {
    Digest::sha256_bytes(label.as_bytes())
}

fn fixture() -> (TestFindingPlan, TestFindingDecision) {
    let findings = ["tests/legacy_archive.rs", "tests/legacy_report.rs"]
        .into_iter()
        .map(|path| TestFindingItem {
            path: path.into(),
            finding_code: "test_weakening".into(),
            diff_digest: digest(path),
        })
        .collect::<Vec<_>>();
    let plan = TestFindingPlan {
        schema_version: 1,
        repository_id: "repository:synthetic".into(),
        work_item_id: "WI-SYNTHETIC".into(),
        contract_digest: digest("contract"),
        base_revision: "base-synthetic".into(),
        candidate_head: "candidate-synthetic".into(),
        source_digest: digest("source"),
        diff_digest: digest("diff"),
        scanner_digest: digest("scanner"),
        findings,
        ineligible_paths: vec![],
    };
    let input = TestFindingDecision {
        plan: plan.clone(),
        decision: "accept_declared_coverage_retirement".into(),
        assurance: "self_declared".into(),
        authorized_by: "synthetic-test-owner".into(),
        authority_source: "isolated test fixture, not a real authorization".into(),
        recorded_by: "agent:synthetic-test".into(),
        recorded_at: "2020-01-01T00:00:00Z".into(),
        dispositions: plan.findings.iter().cloned().map(|finding| TestFindingDisposition {
            finding,
            retired_coverage: "Replay of an unavailable historical Git revision; historical equivalence is not claimed".into(),
            retained_checks: vec!["synthetic current-format integrity rejection and exact byte preservation".into()],
            reason: "Retire only historical-instance dependence, retaining current safety assertions".into(),
        }).collect(),
    };
    (plan, input)
}

#[test]
fn exact_plan_with_explicit_retirement_and_retained_checks_is_valid() {
    let (plan, input) = fixture();
    assert_eq!(validate_test_finding_decision(&plan, &input), Ok(()));
    let mut reordered = input;
    reordered.dispositions.reverse();
    assert_eq!(validate_test_finding_decision(&plan, &reordered), Ok(()));
}

#[test]
fn every_candidate_identity_change_invalidates_a_previous_decision() {
    let (plan, input) = fixture();
    for field in [
        "repository",
        "wi",
        "contract",
        "base",
        "candidate",
        "source",
        "diff",
        "scanner",
        "finding_diff",
        "finding_path",
    ] {
        let mut current = plan.clone();
        match field {
            "repository" => current.repository_id.push_str("-other"),
            "wi" => current.work_item_id.push_str("-other"),
            "contract" => current.contract_digest = digest("other-contract"),
            "base" => current.base_revision.push_str("-other"),
            "candidate" => current.candidate_head.push_str("-other"),
            "source" => current.source_digest = digest("other-source"),
            "diff" => current.diff_digest = digest("other-diff"),
            "scanner" => current.scanner_digest = digest("other-scanner"),
            "finding_diff" => current.findings[0].diff_digest = digest("other-file-diff"),
            "finding_path" => current.findings[0].path.push_str(".other"),
            _ => unreachable!(),
        }
        assert_eq!(
            validate_test_finding_decision(&current, &input).unwrap_err(),
            "test finding binding mismatch or non-reviewable findings",
            "{field}"
        );
    }
}

#[test]
fn missing_duplicate_extra_and_foreign_dispositions_are_rejected() {
    let (plan, input) = fixture();
    for mutation in ["missing", "duplicate", "extra", "foreign", "changed_diff"] {
        let mut changed = input.clone();
        match mutation {
            "missing" => {
                changed.dispositions.pop();
            }
            "duplicate" => changed.dispositions[1] = changed.dispositions[0].clone(),
            "extra" => changed.dispositions.push(changed.dispositions[0].clone()),
            "foreign" => changed.dispositions[0].finding.path = "tests/not-in-plan.rs".into(),
            "changed_diff" => changed.dispositions[0].finding.diff_digest = digest("wrong"),
            _ => unreachable!(),
        }
        assert!(
            validate_test_finding_decision(&plan, &changed).is_err(),
            "{mutation}"
        );
    }
}

#[test]
fn unsupported_and_non_reviewable_plans_cannot_be_accepted_even_if_exactly_bound() {
    for mutation in [
        "empty",
        "schema",
        "unsupported",
        "skip",
        "deleted",
        "unreadable",
        "duplicate_path",
    ] {
        let (mut plan, mut input) = fixture();
        match mutation {
            "empty" => {
                plan.findings.clear();
                input.dispositions.clear();
            }
            "schema" => plan.schema_version = 2,
            "unsupported" => {
                plan.findings[0].finding_code = "test_bypass".into();
                input.dispositions[0].finding = plan.findings[0].clone();
            }
            "skip" | "deleted" | "unreadable" => {
                plan.ineligible_paths.push(format!("tests/{mutation}.rs"))
            }
            "duplicate_path" => {
                plan.findings[1] = plan.findings[0].clone();
                input.dispositions[1] = input.dispositions[0].clone();
            }
            _ => unreachable!(),
        }
        input.plan = plan.clone();
        assert!(
            validate_test_finding_decision(&plan, &input).is_err(),
            "{mutation}"
        );
    }
}

#[test]
fn explicit_self_declared_provenance_and_valid_past_time_are_required() {
    let (plan, input) = fixture();
    for field in [
        "decision",
        "assurance",
        "authorized_by",
        "authority_source",
        "recorded_by",
        "future",
        "invalid_time",
        "no_timezone",
    ] {
        let mut changed = input.clone();
        match field {
            "decision" => changed.decision = "approve".into(),
            "assurance" => changed.assurance = "authenticated".into(),
            "authorized_by" => changed.authorized_by = " \n".into(),
            "authority_source" => changed.authority_source = " \t".into(),
            "recorded_by" => changed.recorded_by.clear(),
            "future" => changed.recorded_at = "9999-01-01T00:00:00Z".into(),
            "invalid_time" => changed.recorded_at = "2020-99-99T00:00:00Z".into(),
            "no_timezone" => changed.recorded_at = "2020-01-01T00:00:00".into(),
            _ => unreachable!(),
        }
        assert!(
            validate_test_finding_decision(&plan, &changed).is_err(),
            "{field}"
        );
    }
}

#[test]
fn each_disposition_requires_nonempty_retirement_reason_and_retained_checks() {
    let (plan, input) = fixture();
    for index in 0..input.dispositions.len() {
        for field in ["retired_coverage", "reason", "no_checks", "blank_check"] {
            let mut changed = input.clone();
            let item = &mut changed.dispositions[index];
            match field {
                "retired_coverage" => item.retired_coverage = " \n".into(),
                "reason" => item.reason.clear(),
                "no_checks" => item.retained_checks.clear(),
                "blank_check" => item.retained_checks.push(" \t".into()),
                _ => unreachable!(),
            }
            assert_eq!(
                validate_test_finding_decision(&plan, &changed).unwrap_err(),
                "unmatched finding or incomplete coverage disposition",
                "{index}: {field}"
            );
        }
    }
}

#[test]
fn unknown_json_fields_are_rejected_at_each_input_level() {
    let (_, input) = fixture();
    for pointer in [
        "",
        "/plan",
        "/plan/findings/0",
        "/dispositions/0",
        "/dispositions/0/finding",
    ] {
        let mut value = serde_json::to_value(&input).unwrap();
        value
            .pointer_mut(pointer)
            .unwrap()
            .as_object_mut()
            .unwrap()
            .insert("unexpectedAuthority".into(), serde_json::json!(true));
        assert!(
            serde_json::from_value::<TestFindingDecision>(value).is_err(),
            "{pointer}"
        );
    }
}

#[test]
fn independent_eligibility_predicate_rejects_bypass_and_mixed_unsafe_facts() {
    use cockpit_repository::{
        TestFindingEligibility as E, TestFindingEligibilityFacts as F, classify_test_finding,
    };
    let clean = F {
        text_available: true,
        complete_source_available: true,
        assertion_count_reduced: true,
        ..F::default()
    };
    assert_eq!(classify_test_finding(clean), E::CountReviewable);
    assert_eq!(
        classify_test_finding(F {
            assertion_count_reduced: false,
            ..clean
        }),
        E::NoFinding
    );
    for facts in [
        F {
            bypass_detected: true,
            ..clean
        },
        F {
            deleted_file: true,
            ..clean
        },
        F {
            skip_or_ambiguous: true,
            ..clean
        },
        F {
            text_available: false,
            ..clean
        },
        F {
            complete_source_available: false,
            ..clean
        },
        F {
            bypass_detected: true,
            deleted_file: true,
            skip_or_ambiguous: true,
            ..clean
        },
    ] {
        assert_eq!(classify_test_finding(facts), E::Ineligible);
        assert_eq!(
            classify_test_finding(F {
                assertion_count_reduced: false,
                ..facts
            }),
            E::Ineligible
        );
    }
}
