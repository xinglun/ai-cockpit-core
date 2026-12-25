use super::*;
use cockpit_verification::gate_plan::{REGISTERED_REPOSITORY_GATE_MANIFEST, load_manifest};

#[test]
fn official_only_inputs_are_pending_not_portable_skips() {
    let manifest = load_manifest(REGISTERED_REPOSITORY_GATE_MANIFEST).unwrap();
    let gate = |id| manifest.gates.iter().find(|gate| gate.id == id).unwrap();
    for (id, reason) in [
        ("docs_governance_integrity", Pending::HostedGovernance),
        ("docs_acceptance", Pending::PostMergeDocumentation),
    ] {
        assert_eq!(pending(gate(id), false, false), Some(reason));
    }
    assert_eq!(pending(gate("workspace_package_tests"), true, true), None);
    assert_eq!(
        pending(gate("ci_windows_native_git_path"), true, true),
        None
    );
    assert_eq!(pending(gate("docs_governance_integrity"), true, true), None);
    let shadow = gate("ci_runtime_shadow_regression");
    assert_eq!(pending(shadow, true, true), None);
    let mut smoke = shadow.clone();
    let mode = smoke.command.iter_mut().find(|arg| *arg == ".").unwrap();
    *mode = "--execute".into();
    assert_eq!(
        pending(&smoke, true, true),
        Some(Pending::HostedShadowPolicy)
    );
    assert_eq!(
        pending(gate("docs_closed_work_item_promotion"), true, true),
        None
    );
}

#[test]
fn explicit_pending_and_missing_are_never_green() {
    assert!(!complete(&[GateState::Pending(Pending::HostedGovernance)]));
    assert!(!complete(&[GateState::NotRun]));
    assert!(!complete(&[GateState::Blocked]));
    assert!(!complete(&[GateState::Failed]));
    assert!(!complete(&[]));
    assert!(complete(&[GateState::Passed]));
}

#[test]
fn handles_only_native_linux_targets_and_exact_modes() {
    assert_eq!(mode("ordinary").unwrap(), Mode::Ordinary);
    assert_eq!(mode("release_tests").unwrap(), Mode::ReleaseTests);
    assert!(mode("release").is_err());
    assert!(matches!(
        native_target(),
        Some("x86_64-unknown-linux-gnu" | "aarch64-unknown-linux-gnu")
    ));
}

#[test]
fn unpinned_source_and_non_dispatch_metadata_are_refused() {
    assert!(pin("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"));
    assert!(!pin("main"));
    assert!(!pin("0000000000000000000000000000000000000000"));
}

#[test]
fn source_governance_receipt_requires_real_source_scope_and_pass() {
    let mut receipt = json!({
        "schemaVersion": 1,
        "documentationPolicyState": "not_applicable_unattached",
        "inventory": [],
        "state": "passed",
    });
    assert!(confirm_source_governance(&receipt));
    receipt["state"] = json!("failed");
    assert!(!confirm_source_governance(&receipt));
    receipt["state"] = json!("passed");
    receipt["documentationPolicyState"] = json!("checked");
    assert!(!confirm_source_governance(&receipt));
}

#[test]
fn only_unattached_terminal_proof_allows_the_stock_documentation_exception() {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir(root.path().join(".ai")).unwrap();
    std::fs::write(root.path().join(".ai/README.md"), "source-only").unwrap();
    let absent = terminal_unavailable(root.path());
    assert!(absent);
    std::fs::write(root.path().join(".ai/project.json"), "{}").unwrap();
    assert!(!terminal_unavailable(root.path()));

    let manifest = load_manifest(REGISTERED_REPOSITORY_GATE_MANIFEST).unwrap();
    let docs = manifest
        .gates
        .iter()
        .find(|gate| gate.id == "docs_acceptance")
        .unwrap();
    let previous = BTreeMap::from([(
        "docs_closed_work_item_promotion".to_owned(),
        dependency_fact(GateState::NotApplicable, UNATTACHED_TERMINAL_REASON),
    )]);
    assert!(dependencies_met(docs, &previous));
    let mut other = docs.clone();
    other.id = "other".into();
    assert!(!dependencies_met(&other, &previous));
    assert!(!dependencies_met(docs, &BTreeMap::new()));
    assert!(complete(&[GateState::Passed, GateState::NotApplicable]));
    assert!(!complete(&[GateState::NotApplicable]));
}

#[test]
fn linux_component_is_written_once_and_retains_exact_run_identity() {
    let temp = tempfile::tempdir().unwrap();
    let expected = json!({"runId": 42, "runAttempt": 2, "formalEvidence": false});
    write_component(temp.path(), &expected).unwrap();
    assert!(write_component(temp.path(), &json!({"runId": 99})).is_err());
    let bytes = std::fs::read(
        temp.path()
            .join("cockpit-linux-native-diagnostic/component.json"),
    )
    .unwrap();
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&bytes).unwrap(),
        expected
    );
}

#[test]
fn merge_base_must_be_one_exact_terminated_git_object() {
    let object = "1234567890abcdef1234567890abcdef12345678";
    assert_eq!(
        single_oid(format!("{object}\n").into_bytes()).unwrap(),
        object
    );
    assert!(single_oid(object.as_bytes().to_vec()).is_err());
    assert!(single_oid(format!("{object}\n{object}\n").into_bytes()).is_err());
    assert!(single_oid(format!("{}\n", "0".repeat(40)).into_bytes()).is_err());
}

#[test]
fn hosted_historical_unavailability_requires_the_registered_optional_absence_receipt() {
    let root = tempfile::tempdir().unwrap();
    let manifest = load_manifest(REGISTERED_REPOSITORY_GATE_MANIFEST).unwrap();
    for (id, evaluation, missing) in [
        (
            "conformance_reference_file_inventory",
            "reference-inventory",
            vec![
                "tests/conformance/reference-source.lock",
                "tests/conformance/v1-reference.lock",
            ],
        ),
        (
            "evaluation_cognitive_benefit",
            "cognitive-benefit",
            vec![".ai/evaluation/cognitive-benefit-cases.json"],
        ),
    ] {
        let gate = manifest.gates.iter().find(|gate| gate.id == id).unwrap();
        let receipt = json!({
            "schemaVersion":1, "evaluation":evaluation, "mode":"optional", "coverageClaimed":false,
            "state":"unavailable", "reason":HISTORICAL_UNAVAILABLE_REASON, "missingInputs":missing,
        });
        let check = |gate, exit, stdout: &str, stderr| {
            confirmed_historical_unavailable(root.path(), gate, exit, stdout, stderr)
        };
        let text = receipt.to_string();
        assert!(check(gate, Some(3), &text, ""));
        assert!(!check(gate, Some(0), &text, ""));
        assert!(!check(gate, Some(3), "", ""));
        assert!(!check(gate, Some(3), &text, "unexpected stderr"));
        let mut forged = receipt.clone();
        forged["coverageClaimed"] = json!(true);
        assert!(!check(gate, Some(3), &forged.to_string(), ""));
        let mut altered = gate.clone();
        altered.command.pop();
        assert!(!check(&altered, Some(3), &text, ""));
        let input = root.path().join(missing[0]);
        std::fs::create_dir_all(input.parent().unwrap()).unwrap();
        std::fs::write(&input, "{}").unwrap();
        assert!(!check(gate, Some(3), &text, ""));
        std::fs::remove_file(input).unwrap();
    }
}
